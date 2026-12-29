import { preview } from 'vite';
import { chromium } from 'playwright-core';
import assert from 'node:assert/strict';
import { capture, checkFocus, viewports } from './design-helpers.mjs';

// Synthetic IPC responses live only in the browser test, outside the app bundle.
function fixture() {
  const server = 'https://chat.invalid';
  const user = { id: 'me', handle: '林青' };
  const contacts = ['顾南', '张雨宁', '陈知行', '宋文', '简乐', '许晨'].map((handle, i) => ({ id: 'user' + i, handle }));
  const replies = ['两点在一楼碰面。', '收到，谢谢！', '新版封面已经放进共享文件夹了，方便时帮我看一下。', '下周三见。', '我带相机过去。', '好的，晚点再聊。'];
  const now = Date.now();
  const conversations = contacts.map((person, i) => ({
    id: 'chat' + i, members: [user, person], title: null, activity_at: now - 60000 * (5 + i * 25),
    preview: replies[i], preview_seq: 3, latest_seq: 3, unread: i === 2 ? 2 : 0,
    read_through: i === 2 ? 1 : 3, pinned: i === 0, muted: i === 3, manual_unread: false,
  }));
  const directory = { contacts, conversations, pending_contacts: [], remarks: {}, names: {}, avatars: {}, read_receipts: false };
  const update = { directory, server_now: now, revision: 1, latest_ai_seq: 0, recalled: [], deleted: [] };
  const items = ['下午去图书馆吗？', '好呀，几点出发？', replies[0]].map((text, i) => ({
    text, seq: i + 1, conversation_id: 'chat0', sender: i === 1 ? user : contacts[0],
    created_at: now - (7 - i) * 60000, recalled: false, attachment: null,
  }));
  const label = 'main';
  let next = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label }, currentWebview: { label } },
    transformCallback: () => ++next, unregisterCallback() {},
    invoke: async command => {
      switch (command) {
        case 'preferences': return { server, official_server: server, app_language: 'zh-CN', private_quiet: false, active_session: { user, server } };
        case 'local_update':
        case 'sync': return update;
        case 'directory': return directory;
        case 'ai_terms': return { accepted: true };
        case 'private_list': return { rooms: [], prompt: null };
        case 'messages': return { items, has_more: false };
        case 'ai_assistants': case 'transfers': case 'ai_prompts': case 'ai_jobs': case 'ai_replies': case 'hidden_group_conversations': return [];
        case 'plugin:event|listen': return ++next;
        default: return null;
      }
    },
  };
}

const app = await preview({ preview: { host: '127.0.0.1', port: 0 } });
const origin = 'http://127.0.0.1:' + app.httpServer.address().port;
try {
  const browser = await chromium.launch({ channel: process.env.DESIGN_BROWSER || 'chrome' });
  try {
    for (const [size, width, height] of viewports) {
      const mobile = size !== 'desktop';
      const device = size === 'phone' ? 'iPhone' : 'iPad';
      const page = await browser.newPage({
        viewport: { width, height }, locale: 'zh-CN', hasTouch: mobile, isMobile: mobile,
        userAgent: 'Mozilla/5.0 (' + (mobile ? device : 'Windows NT 10.0; Win64; x64') + ') AppleWebKit/537.36',
        reducedMotion: 'reduce',
      });
      page.setDefaultTimeout(5000);
      const errors = [];
      page.on('pageerror', err => { errors.push(err.message); console.error(err.message); });
      await page.route('**/*', route => new URL(route.request().url()).origin === origin
        ? route.continue() : route.abort());
      await page.addInitScript(fixture);
      await page.goto(origin);
      const chat = page.locator('.conversation-row').filter({ hasText: '顾南' });
      await chat.waitFor();
      await capture(page, size + '-list');
      const search = page.locator('.chat-list .workspace-search');
      const avatar = chat.locator('.chat-avatar-slot');
      assert(Math.abs((await search.boundingBox()).x - (await avatar.boundingBox()).x) <= 1,
        'Search and avatar edges diverged');
      await search.locator('input').fill('顾南');
      assert.equal(await page.locator('.conversation-row').count(), 1);
      await search.locator('input').fill('');
      await chat.click();
      await page.getByText('下午去图书馆吗？', { exact: true }).waitFor();
      await capture(page, size + '-chat');
      const row = page.locator('.chat-view .message-row').first();
      const bar = page.locator('.chat-view .composer-box');
      assert(Math.abs((await row.boundingBox()).x - (await bar.boundingBox()).x) <= 1,
        'Message and composer edges diverged');
      const editor = page.locator('.chat-view .composer-text');
      await editor.fill('草稿');
      await editor.press('Shift+Enter');
      assert.equal(await editor.inputValue(), '草稿\n');
      await checkFocus(page, editor);
      if (size === 'phone') {
        await page.getByRole('button', { name: '返回聊天列表' }).click();
        await chat.waitFor();
        await chat.click();
        assert.equal(await editor.inputValue(), '草稿\n');
      }
      assert.deepEqual(errors, []);
      await page.close();
      console.log(size, 'OK');
    }
  } finally {
    await browser.close();
  }
} finally {
  app.httpServer.close();
}
