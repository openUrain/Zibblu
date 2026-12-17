import { useId } from "react";
import type { ComponentPropsWithRef, ReactElement, ReactNode } from "react";

type FieldProps = {
  label: string | ReactElement;
  prefixIcon?: ReactNode;
  trailingAction?: ReactNode;
  fieldClass?: string;
  sharedOutline?: boolean;
} & (
  | ({ multiline: true } & ComponentPropsWithRef<"textarea">)
  | ({ multiline?: false } & ComponentPropsWithRef<"input">)
);

export function FloatingField({ label, prefixIcon, trailingAction, fieldClass = "", sharedOutline, ...control }: FieldProps) {
  const generatedId = useId();
  const id = control.id ?? generatedId;
  const placeholder = control.placeholder || " ";
  let editor;
  if (control.multiline) {
    const { multiline, ...props } = control;
    editor = <textarea {...props} id={id} placeholder={placeholder} />;
  } else {
    const { multiline, ...props } = control;
    editor = <input {...props} id={id} placeholder={placeholder} />;
  }
  // A native legend leaves a real gap in the stroke, even on translucent backgrounds.
  const outline = <fieldset className="field-outline" aria-hidden="true">
    <legend>{label}</legend>
  </fieldset>;
  const field = <div className={`floating-field ${fieldClass}`}>
    {prefixIcon && <span className="field-icon" aria-hidden="true">{prefixIcon}</span>}
    {editor}
    <label className="field-label" htmlFor={id}>{label}</label>
    {trailingAction}
    {!sharedOutline && outline}
  </div>;
  return sharedOutline ? <>{field}{outline}</> : field;
}
