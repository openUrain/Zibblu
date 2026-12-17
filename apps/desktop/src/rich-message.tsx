import type { Element, ElementContent } from "hast";
import { toJsxRuntime } from "hast-util-to-jsx-runtime";
import { Check, CircleAlert, Copy } from "./icons";
import { lazy, memo, Suspense, useContext, useEffect, useMemo, useState } from "react";
import { Fragment, jsx, jsxs } from "react/jsx-runtime";
import type { Components } from "hast-util-to-jsx-runtime";
import type { WebSource } from "./ai-api";
import { copyText } from "./context-menu";
import { LanguageContext, t } from "./locale";
import { RichLink } from "./rich-links";
import { renderMessage } from "./rich-markdown";

const runtime = { Fragment, jsx, jsxs };

function codeContent(node?: Element) {
  const code = node?.children[0];
  if (code?.type !== "element" || code.tagName !== "code") return;
  const language = Array.isArray(code.properties.className)
    ? code.properties.className.find(value => typeof value === "string" && value.startsWith("language-")) : undefined;
  return {
    language: typeof language === "string" ? language.slice(9, 9 + 32) : "",
    text: code.children.map(child => child.type === "text" ? child.value : "").join("").replace(/\n$/, ""),
  };
}

// Opening a chat should not load six code grammars. The code, copy action and scroll
// surface are usable immediately, even when the optional syntax module is unavailable.
type Code = { language: string; text: string };
const HighlightedCode = lazy(() => import("./code-highlighter").then(({ highlight }) => ({
  default: memo(function HighlightedCode({ language, text }: Code) {
    try {
      const tree = highlight(language, text);
      return tree ? toJsxRuntime(tree, runtime) : text;
    } catch { return text; }
  }),
})).catch(() => ({ default: memo(({ text }: Code) => text) })));

function CodeBlock({ language, text }: Code) {
  const [status, setStatus] = useState<"copied" | "failed">();
  useEffect(() => {
    if (!status) return;
    const timer = window.setTimeout(() => setStatus(undefined), 2000);
    return () => window.clearTimeout(timer);
  }, [status]);
  const label = t("Copy code", "复制代码");
  const feedback = status === "copied" ? t("Copied", "已复制") : status === "failed" ? t("Copy failed", "复制失败") : "";
  const Icon = status === "copied" ? Check : status === "failed" ? CircleAlert : Copy;
  return <div className="rich-code">
    <div className="rich-code-actions">
      <span>{language || t("Code", "代码")}</span>
      <button type="button" className="icon-button" data-status={status} aria-label={label} title={feedback || label} onClick={() => {
        setStatus(undefined);
        void copyText(text).then(() => setStatus("copied")).catch(() => setStatus("failed"));
      }}><Icon key={status} size={16} aria-hidden="true" /></button>
    </div>
    <pre className="rich-scroll" tabIndex={0} aria-label={t("Code", "代码")}><code>
      {language && text.length <= 8192
        ? <Suspense fallback={text}><HighlightedCode language={language} text={text} /></Suspense> : text}
    </code></pre>
    <span className="sr-only" role="status">{feedback}</span>
  </div>;
}

function containsImage(children: ElementContent[]): boolean {
  return children.some(child => child.type === "element" && (child.tagName === "img" || containsImage(child.children)));
}

function components(privateRoom: boolean): Partial<Components> {
  return {
    input: ({ checked }) => <input type="checkbox" disabled checked={checked} aria-label={t("Task", "任务")} />,
    a: ({ node, href, children }) => node && containsImage(node.children) ? <>{children}</>
      : <RichLink source={href ?? ""} privateRoom={privateRoom}>{children}</RichLink>,
    img: ({ src, alt }) => <RichLink source={src ?? ""} image privateRoom={privateRoom}>
      {alt?.trim() || t("Image", "图片")}
    </RichLink>,
    pre: ({ node, children }) => {
      const code = codeContent(node);
      return code ? <CodeBlock {...code} /> : <pre>{children}</pre>;
    },
    table: ({ node: _node, ...props }) => <div className="rich-scroll" tabIndex={0} role="group" aria-label={t("Table", "表格")}>
      <table {...props} />
    </div>,
    span: ({ node: _node, ...props }) => props.className?.includes("rich-formula-block")
      ? <span {...props} tabIndex={0} role="group" aria-label={t("Formula", "公式")} />
      : <span {...props} />,
  };
}

const normalComponents = components(false);
const privateComponents = components(true);

export const RichMessage = memo(function RichMessage({ text, cacheKey, privateRoom = false, webSources }: {
  text?: string | null; cacheKey?: object; privateRoom?: boolean; webSources?: WebSource[];
}) {
  const language = useContext(LanguageContext);
  const tree = useMemo(() => text ? renderMessage(text, privateRoom ? undefined : cacheKey,
    privateRoom ? undefined : webSources) : null, [text, cacheKey, privateRoom, webSources]);
  const body = useMemo(() => tree ? toJsxRuntime(tree, {
    ...runtime, components: privateRoom ? privateComponents : normalComponents, passNode: true, elementAttributeNameCase: "react",
  }) : null, [tree, privateRoom, language]);
  return <div className={tree ? "bubble rich-message rich-markdown" : "bubble rich-message"}>{body ?? text}</div>;
});
