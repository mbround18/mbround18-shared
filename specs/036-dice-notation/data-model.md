# Data model: mbr-dice

`RollResolution` serialises as ThunderForge stores it today:

```json
{ "formula": "2d6r1x + 3",
  "dice": [{ "sides": {"Numeric": 6}, "rolls": [1, 6, 3], "steps": ["Reroll", "Explode"],
             "kept": true, "final_value": 9 }],
  "kind": {"Total": 16.0} }
```

| Field | Rule |
|---|---|
| `sides` | `{"Numeric": n}`, `"Fate"` (-1, 0, 1) or `"Coin"` (0 tails, 1 heads) |
| `rolls` | in order rolled, never empty when written here |
| `steps` | `steps[i]` explains `rolls[i + 1]`; missing in old records |
| `final_value` | sum of the counted rolls after clamps; old records keep the value they stored |
| `kind` | `{"Total": f64}` or `{"SuccessCount": i64}`, decided by the formula |
