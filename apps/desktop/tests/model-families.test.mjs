import assert from "node:assert/strict";
import { after, test } from "node:test";
import { readFile } from "node:fs/promises";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { aiProviders, assistantMention, providerLabel, familyModel, familyModels, hasCatalog, managed, managedProviders } =
  await vite.ssrLoadModule("/src/ai-api.ts");

test("all managed model families share an account route without a separate assistant", () => {
  assert.deepEqual(managedProviders.map(id => aiProviders[id].label), ["DeepSeek", "Grok", "Gemini", "OpenAI"]);
  assert.equal(new Set(managedProviders.map(id => aiProviders[id].base)).size, 1);
  assert.ok(managedProviders.every(id => managed(id) && !aiProviders[id].model));
  assert.deepEqual(Object.keys(aiProviders).sort(), [...managedProviders].sort());
});

test("only the official server offers the shared catalog", () => {
  assert.equal(hasCatalog("https://zibblu-api.openurain.com/"), true);
  assert.equal(hasCatalog("https://zibblu-api.openurain.com.example/"), false);
  assert.equal(hasCatalog("http://zibblu-api.openurain.com"), false);
  assert.equal(hasCatalog("https://example.com"), false);
});

test("only live choices are offered and the default cannot cross families", () => {
  const quota = { default_model: "catalog-b", models: [
    { family: "gemini", id: "catalog-a" }, { family: "gemini", id: "catalog-b" },
    { family: "deepseek", id: "gemini-with-misleading-name" },
  ] };
  assert.equal(familyModel(quota, "managed_gemini")?.id, "catalog-b");
  assert.equal(familyModel(quota, "managed_gemini", "catalog-a")?.id, "catalog-a");
  assert.equal(familyModel(quota, "managed_gemini", "removed"), undefined);
  assert.deepEqual(familyModels(quota, "managed_deepseek"), [quota.models[2]]);
  assert.equal(familyModel(quota, "managed_grok"), undefined);
  assert.equal(familyModel(quota, "open_ai"), undefined);
  quota.models = [];
  assert.equal(familyModel(quota, "managed_gemini", "catalog-a"), undefined);
});

test("assistant prefixes fold only for matching and preserve the prompt", () => {
  for (const name of ["Mira", "MiRa", "किरण", "İris", "星光_Ai-2"]) {
    const lookup = name.toLowerCase();
    for (const entered of [name, lookup]) {
      const draft = "@" + entered;
      assert.deepEqual(assistantMention(draft), { prefix: lookup, editing: true, prompt: "" });
      assert.deepEqual(assistantMention("  " + draft + "   Ask THIS"), {
        prefix: lookup, editing: false, prompt: "Ask THIS",
      });
    }
  }
  assert.equal(assistantMention("contact@example.org"), undefined);
  assert.equal(assistantMention("email @Mira"), undefined);
  assert.equal(assistantMention("@")?.editing, true);
  assert.equal(assistantMention("@Mira ")?.editing, false);
});

test("one vendor alias survives switching models and never relabels historical direct messages", () => {
  const assistants = [{provider: "managed_openai", model: "old", name: "Lumi"}];
  assert.equal(providerLabel(assistants, "managed_openai"), "Lumi · OpenAI");
  assistants[0].model = "new";
  assert.equal(providerLabel(assistants, "managed_openai"), "Lumi · OpenAI");
  assert.equal(providerLabel(assistants, "open_ai"), "OpenAI");
  assert.equal(assistantMention("@Lumi hello").prefix, "lumi");
});

test("newest models first within a provider, with a stable current choice", () => {
  const quota = {default_model: "older", models: [
    {family:"openai", id:"older", name:"gpt-6", created: 1691000200},
    {family:"openai", id:"snapshot", name:"gpt-5.9", created: 1731000200},
    {family:"openai", id:"v9", name:"gpt-5.9"},
    {family:"openai", id:"v10", name:"gpt-5.10"},
    {family:"gemini", id:"other", name:"gemini-2.0"},
  ]};
  assert.deepEqual(familyModels(quota, "managed_openai").map(m => m.id), ["v10","snapshot","older","v9"]);
  assert.equal(familyModel(quota,"managed_openai")?.id, "older");
  assert.equal(familyModel(quota,"managed_openai","v9")?.id, "v9");
  assert.equal(quota.models[0].id, "older");
});

test("unapproved accounts distinguish AI permission from a paused service or a weekly limit",async () => {
  const { limitMessage }=await vite.ssrLoadModule("/src/platform-quota.tsx");
  assert.match(limitMessage({paused:true,ai_allowed:false}),/not authorized|未获授权/i);
  assert.doesNotMatch(limitMessage({paused:true,ai_allowed:true}),/not authorized|未获授权/i);
});

test("only Gateway destinations are exposed by native and renderer clients",async () => {
  for (const name of ["src/ai-api.ts","src/ai.tsx","src/builtin-assistant.tsx","src-tauri/src/ai.rs","src-tauri/src/ai_agent.rs","src-tauri/src/ai_windows.rs","src-tauri/src/ios.rs","src-tauri/src/lib.rs","../../crates/core/src/assistant.rs","../../crates/core/src/assistant/web_search.rs"]) {
    const source=await readFile(new URL("../"+name,import.meta.url),"utf8");
    assert.ok(!/api\.(?:openai\.com|deepseek\.com|x\.ai)|ai_test_connection|personalProviders|protect_key\(|discover_models\(/.test(source),name);
  }
});
