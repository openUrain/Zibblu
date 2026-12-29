import assert from 'node:assert/strict';
import { join } from 'node:path';

export const viewports = [
  ['phone', 390, 844],
  ['tablet', 820, 1180],
  ['desktop', 1440, 900],
];

export async function capture(page, name) {
  await page.evaluate(() => document.fonts.ready);
  const { overflow, space, action, type } = await page.evaluate(() => {
    const root = document.documentElement;
    const style = getComputedStyle(root);
    const read = name => style.getPropertyValue(name).trim();
    return {
      overflow: root.scrollWidth - innerWidth,
      space: read('--space-4'),
      type: read('--ou-type-body'),
      action: read('--ou-hit-touch'),
    };
  });
  assert.deepEqual([space, type, action], ['16px', '14px', '44px'], 'Check the shared CSS import');
  await page.screenshot({
    path: join(process.env.DESIGN_OUT || '../../.local/design', name + '.png'),
    animations: 'disabled', caret: 'hide',
  });
  assert(overflow <= 1, name + ' horizontal overflow: ' + overflow);
}

export async function checkFocus(page, target) {
  await target.click();
  assert(await target.evaluate(el => el === document.activeElement), 'Pointer must focus the tested control');
  const ring = () => page.evaluate(() => {
    const style = getComputedStyle(document.activeElement);
    return style.outlineStyle !== 'none' && parseFloat(style.outlineWidth) > 0;
  });
  assert.equal(await ring(), false, 'Pointer focus ring');
  await page.keyboard.press('Tab');
  assert(!await target.evaluate(el => el === document.activeElement), 'Tab must move focus');
  assert.equal(await ring(), true, 'Missing keyboard focus ring');
}
