// From one typed idea to the steps that make it.
import type { Step } from "./api.ts";

export type Make = "storyboard" | "picture" | "clip" | "sticker" | "words" | "card";

export const MAKES: readonly { value: Make; label: string; detail: boolean }[] = [
  { value: "storyboard", label: "Storyboard", detail: false },
  { value: "picture", label: "Picture", detail: true },
  { value: "clip", label: "Clip", detail: true },
  { value: "sticker", label: "Sticker", detail: true },
  { value: "card", label: "Card", detail: false },
  { value: "words", label: "Words", detail: false },
];

const text = (id: string, ask: string, idea: string): Step => ({ id, kind: "text", prompt: `${ask}\n\n${idea}` });

/** The steps that make `idea`. With `detail`, the language model fleshes it out first. */
export function fromIdea(make: Exclude<Make, "storyboard">, idea: string, detail: boolean): Step[] {
  const first = detail
    ? [text("detail", "Describe one picture of this for a painter, in under 60 words: who or what, where, the light and the art style.", idea)]
    : [];
  const prompt = detail ? "{{detail}}" : idea;
  switch (make) {
    case "words":
      return [{ id: "words", kind: "text", prompt: idea }];
    case "picture":
      return [...first, { id: "picture", kind: "image", prompt, width: 1024, height: 1024, seed: null }];
    case "clip":
      return [
        ...first,
        { id: "picture", kind: "image", prompt, width: 1152, height: 768, seed: null },
        { id: "clip", kind: "video", prompt, from: "picture", seconds: 4, looping: false, tier: "draft", seed: null },
      ];
    case "sticker":
      return [...first, { id: "sticker", kind: "svg", route: "trace", prompt, from: null, palette: 12 }];
    case "card":
      return [
        text("name", "Invent a short name for this. Answer with only the name.", idea),
        text("story", "Write two or three sentences for a game card about this. Its name is {{name}}.", idea),
        { id: "picture", kind: "image", prompt: idea, width: 1152, height: 768, seed: null },
        { id: "card", kind: "card", title: "{{name}}", body: "{{story}}", from: "picture" },
      ];
  }
}
