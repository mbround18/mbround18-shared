# Data model: mbr-imagegen

| Type | Fields | Rules |
|---|---|---|
| `GenerateRequest` | `prompt: String`, `negative_prompt: String`, `width: u32`, `height: u32`, `seed: Option<u64>`, `run_label: String`, `max_bytes: u64` | `validate()`: width, height and max_bytes > 0, else `Invalid(field)`. `Debug` prints the lengths of the prompt and the negative prompt, never the text. |
| `GeneratedImage` | `bytes: Bytes`, `content_type: String`, `seed_used: Option<u64>` | `bytes.len() <= max_bytes`. `Debug` prints the byte count, not the bytes. |
| `GeneratorInfo` | `adapter: &'static str`, `model_label: String`, `workflow_fingerprint: Option<String>` | `adapter` is `comfyui` or `mem` for the shipped adapters. |
| `GenerateError` | see research R2 | `code()` is one of `generator_unreachable`, `workflow_refused`, `out_of_memory`, `bad_output`, `cancelled`, `timeout`, `other`. |
| `Workflow` | `nodes: Map`, `metadata: Map`, `fingerprint: String`, `output_node: String` | Loaded with `Workflow::load(bytes, output_node)`; refusals are `WorkflowError`. The fingerprint is `sha256:` plus 64 lowercase hex digits of the exact bytes. |
| `Fill<'a>` | `prompt`, `negative_prompt`, `seed`, `width`, `height` | Typed values for the placeholders. |
| `Placeholder` | `Prompt`, `NegativePrompt`, `Seed`, `Width`, `Height` | Matched only as a whole string value: `"$prompt"` and so on. |
| `WorkflowError` | `NotJson`, `NotApiFormat(String)`, `NoPrompt`, `NoOutputNode`, `SeveralOutputNodes`, `UnknownOutputNode(String)` | Each refusal is a distinct variant (FR-020). |

## ComfyUI run states (one `generate` call)

```text
validate ─▶ cancelled? ──yes──▶ Cancelled (nothing sent)
              │no
              ▼
           submit ──refused──▶ Refused / Unreachable / Timeout
              │prompt_id
              ▼
   ┌──────▶ poll history ──error status──▶ OutOfMemory | Refused
   │          │ no entry / not done
   └──pause◀──┘        │ image found          │ completed, no image ─▶ BadOutput
     (cancel ─▶ queue check ─▶ interrupt | dequeue | nothing ─▶ Cancelled)
                       ▼
                 fetch /view (cap, content type; cancel ─▶ Cancelled) ─▶ GeneratedImage
```
