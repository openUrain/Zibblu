import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { aiProviders, assistantMention, familyModel, familyModels, hasCatalog, managed, managedProviders, personalProviders } =
  await vite.ssrLoadModule("/src/ai-api.ts");

test("the three model families share an account route without a separate assistant", () => {
  assert.deepEqual(managedProviders.map(id => aiProviders[id].label), ["DeepSeek", "Grok", "Gemini"]);
  assert.equal(new Set(managedProviders.map(id => aiProviders[id].base)).size, 1);
  assert.ok(managedProviders.every(id => managed(id) && !aiProviders[id].model));
  assert.ok(personalProviders.every(id => !managed(id)));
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
