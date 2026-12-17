import bash from "highlight.js/lib/languages/bash";
import javascript from "highlight.js/lib/languages/javascript";
import json from "highlight.js/lib/languages/json";
import python from "highlight.js/lib/languages/python";
import rust from "highlight.js/lib/languages/rust";
import typescript from "highlight.js/lib/languages/typescript";
import { createLowlight } from "lowlight";

const highlighter = createLowlight({ bash, javascript, json, python, rust, typescript });
highlighter.registerAlias({ bash: ["sh", "shell"], typescript: ["ts"], javascript: ["js"], python: ["py"], rust: ["rs"] });

export function highlight(language: string, text: string) {
  const name = language.toLowerCase();
  if (text.length > 8192 || !highlighter.registered(name)) return;
  try { return highlighter.highlight(name, text); }
  catch { return undefined; }
}
