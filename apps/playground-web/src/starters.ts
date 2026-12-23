import type { Step } from "./api.ts";

export interface Starter {
  name: string;
  about: string;
  steps: Step[];
}

const NAME_ONLY = "Answer with the name only.";

export const STARTERS: readonly Starter[] = [
  {
    name: "Tiny monster card",
    about: "Name, lore, portrait, printable card",
    steps: [
      { id: "name", kind: "text", prompt: `Invent a name for a very small, very cute owlbear cub. ${NAME_ONLY}` },
      {
        id: "lore",
        kind: "text",
        prompt:
          "Write three short sentences about {{name}}, a baby owlbear: what it hoards, what scares it, and how to befriend it.",
      },
      {
        id: "portrait",
        kind: "image",
        prompt:
          "a fluffy baby owlbear cub, half owl half bear, huge round eyes, tiny satchel, sitting on a mossy log, storybook watercolour, soft morning light",
        width: 1024,
        height: 1024,
        seed: null,
      },
      { id: "card", kind: "card", title: "{{name}}", body: "{{lore}}", from: "portrait" },
    ],
  },
  {
    name: "Living tavern",
    about: "A picture that becomes a looping clip",
    steps: [
      {
        id: "tavern",
        kind: "image",
        prompt:
          "inside a cosy fantasy tavern at night, stone hearth with a roaring fire, wooden tables, hanging lanterns, a cat asleep by the fire, painterly, warm light",
        width: 1152,
        height: 768,
        seed: null,
      },
      {
        id: "loop",
        kind: "video",
        prompt: "the fire flickers in the hearth, lanterns sway gently, embers rise, still camera, cosy tavern at night",
        from: "tavern",
        seconds: 3,
        looping: true,
        tier: "draft",
        seed: null,
      },
    ],
  },
  {
    name: "Dice goblin sticker",
    about: "A picture traced into flat shapes",
    steps: [
      {
        id: "goblin",
        kind: "image",
        prompt:
          "die-cut sticker of a cute chubby goblin hugging a giant twenty-sided die, flat colours, bold clean outline, plain white background",
        width: 1024,
        height: 1024,
        seed: null,
      },
      { id: "sticker", kind: "svg", route: "trace", prompt: "", from: "goblin", palette: 12 },
    ],
  },
  {
    name: "Suspicious potion",
    about: "Label text, bottle, item card",
    steps: [
      { id: "potion", kind: "text", prompt: `Invent a name for a slightly unreliable magic potion. ${NAME_ONLY}` },
      {
        id: "effect",
        kind: "text",
        prompt:
          "Describe the potion “{{potion}}” for players: one sentence on what it does, one on its silly side effect, one on how it tastes.",
      },
      {
        id: "bottle",
        kind: "image",
        prompt:
          "a round glass potion bottle with a cork and a paper tag, glowing swirling liquid with tiny stars in it, on a wooden shelf, storybook illustration",
        width: 1024,
        height: 1024,
        seed: null,
      },
      { id: "card", kind: "card", title: "{{potion}}", body: "{{effect}}", from: "bottle" },
    ],
  },
  {
    name: "Party crest",
    about: "A shield as a scalable sticker",
    steps: [
      {
        id: "crest",
        kind: "svg",
        route: "trace",
        prompt: "a heraldic shield with a smiling red dragon curled around a gold twenty-sided die, simple bold shapes",
        from: null,
        palette: 8,
      },
    ],
  },
  {
    name: "Meet the familiar",
    about: "Every kind of step in one go",
    steps: [
      { id: "name", kind: "text", prompt: `Invent a name for a wizard's familiar: a small dragon who loves tea. ${NAME_ONLY}` },
      {
        id: "story",
        kind: "text",
        prompt: "In three short sentences, tell how {{name}}, a tiny tea-loving dragon, met its wizard.",
      },
      {
        id: "portrait",
        kind: "image",
        prompt:
          "a tiny round green baby dragon curled up in a teacup, steam rising, wizard's desk with books and candles, storybook watercolour",
        width: 1024,
        height: 1024,
        seed: null,
      },
      { id: "sticker", kind: "svg", route: "trace", prompt: "", from: "portrait", palette: 16 },
      {
        id: "clip",
        kind: "video",
        prompt: "the tiny dragon breathes slowly and blinks, steam curls up from the teacup, candles flicker, still camera",
        from: "portrait",
        seconds: 3,
        looping: false,
        tier: "draft",
        seed: null,
      },
      { id: "card", kind: "card", title: "{{name}}", body: "{{story}}", from: "portrait" },
    ],
  },
];
