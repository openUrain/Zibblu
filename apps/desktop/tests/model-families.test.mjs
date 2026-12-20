import assert from "node:assert/strict";
import { after, test } from "node:test";
import { createServer } from "vite";

const vite = await createServer({ configFile: false, server: { watch: null, ws: false }, appType: "custom" });
after(() => vite.close());
const { aiProviders, familyModel, familyModels, managed, managedProviders, personalProviders } =
  await vite.ssrLoadModule("/src/ai-api.ts");

test("the four model families share an account route without a separate assistant", () => {
  assert.deepEqual(managedProviders.map(id => aiProviders[id].label), ["DeepSeek", "GPT", "Grok", "Gemini"]);
  assert.equal(new Set(managedProviders.map(id => aiProviders[id].base)).size, 1);
  assert.ok(managedProviders.every(id => managed(id) && !aiProviders[id].model));
  assert.ok(personalProviders.every(id => !managed(id)));
});

test("only live choices are offered and the default cannot cross families", () => {
  const quota = { default_model: "catalog-b", models: [
    { family: "gemini", id: "catalog-a" }, { family: "gemini", id: "catalog-b" },
    { family: "deepseek", id: "gemini-with-misleading-name" },
  ] };
  assert.equal(familyModel(quota, "managed_gemini")?.id, "catalog-b");
  assert.equal(familyModel(quota, "managed_gemini", "catalog-a")?.id, "catalog-a");
  assert.deepEqual(familyModels(quota, "managed_deepseek"), [quota.models[2]]);
  assert.equal(familyModel(quota, "managed_grok"), undefined);
  assert.equal(familyModel(quota, "open_ai"), undefined);
  quota.models = [];
  assert.equal(familyModel(quota, "managed_gemini", "catalog-a"), undefined);
});
