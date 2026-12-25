import { useState, type ReactNode } from "react";
import type { Tier } from "./api.ts";

const TIERS: readonly { value: Tier; label: string }[] = [
  { value: "draft", label: "Draft, rough" },
  { value: "preview", label: "Preview" },
  { value: "final", label: "Final, best" },
];

export function Field({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <label className="field">
      <span>{label}</span>
      {children}
    </label>
  );
}

export function Seed({ value, onChange }: { readonly value: number | null; readonly onChange: (seed: number | null) => void }) {
  return (
    <Field label="Seed">
      <input
        type="text"
        inputMode="numeric"
        placeholder="random"
        value={value ?? ""}
        onChange={(e) => {
          const digits = e.target.value.replace(/\D/g, "").slice(0, 15);
          onChange(digits === "" ? null : Number(digits));
        }}
      />
    </Field>
  );
}

/** A number box that lets you clear it while typing and settles inside its range. */
export function Amount(props: {
  readonly label: string;
  readonly min: number;
  readonly max: number;
  readonly value: number;
  readonly onChange: (value: number) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const settle = (): void => {
    const typed = Number.parseInt(draft ?? "", 10);
    if (!Number.isNaN(typed)) props.onChange(Math.min(props.max, Math.max(props.min, typed)));
    setDraft(null);
  };
  return (
    <Field label={props.label}>
      <input
        type="number"
        min={props.min}
        max={props.max}
        value={draft ?? props.value}
        onChange={(e) => {
          setDraft(e.target.value);
          const typed = e.target.valueAsNumber;
          if (Number.isInteger(typed) && typed >= props.min && typed <= props.max) props.onChange(typed);
        }}
        onBlur={settle}
      />
    </Field>
  );
}

export function Quality({ value, onChange }: { readonly value: Tier; readonly onChange: (tier: Tier) => void }) {
  return (
    <Field label="Quality">
      <select value={value} onChange={(e) => { onChange(e.target.value as Tier); }}>
        {TIERS.map((t) => (
          <option key={t.value} value={t.value}>
            {t.label}
          </option>
        ))}
      </select>
    </Field>
  );
}

/** One of a few named things. */
export function Choice<T extends string>(props: {
  readonly label: string;
  readonly value: T;
  readonly choices: Readonly<Record<T, string>>;
  readonly onChange: (value: T) => void;
}) {
  const { label, value, choices, onChange } = props;
  const all = Object.keys(choices) as T[];
  return (
    <Field label={label}>
      <select value={value} onChange={(e) => { onChange(all.find((c) => c === e.target.value) ?? value); }}>
        {all.map((c) => <option key={c} value={c}>{choices[c]}</option>)}
      </select>
    </Field>
  );
}
