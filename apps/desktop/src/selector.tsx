import type { ComponentPropsWithRef } from "react";

export function Selector({ className = "", onKeyDown, ...props }: ComponentPropsWithRef<"select">) {
  return <select {...props} className={`zibblu-selector ${className}`.trim()} onKeyDown={event => {
    onKeyDown?.(event);
    // Dismiss the native picker before an enclosing dialog or editor handles Escape.
    if (event.key === "Escape" && !event.nativeEvent.isComposing
      && globalThis.CSS?.supports("selector(select:open)") && event.currentTarget.matches(":open")) {
      event.stopPropagation();
    }
  }} />;
}
