import { Search } from "./icons";
import type { ComponentPropsWithRef } from "react";
import { FloatingField } from "./floating-field";
import { windows } from "./window-chrome";

type WorkspaceSearchProps = Pick<ComponentPropsWithRef<"input">, "value" | "onChange" | "ref" | "aria-controls"> & {
  label: string;
  otherIconSize?: number;
};

export function WorkspaceSearchField({ otherIconSize = 16, ...field }: WorkspaceSearchProps) {
  return <FloatingField {...field} fieldClass="search workspace-search" type="search"
    prefixIcon={<Search size={windows ? undefined : otherIconSize} strokeWidth={2} />} />;
}
