# Vein `dump-layout` Golden Tests

Ladybird-style deterministic layout-tree & stacking-context text dumps produced by:

```
vein dump-layout <input.html> --size 800x600 --ahem
```

## Canonical Dump Format
Each node is indented by 2 spaces per nesting level:
```
<BoxKind> <<tag>[#id][.cls]> at [x,y] [ml+bl+pl w pr+br+mr] [mt+bt+pt h pb+bb+mb] [FC]
```
- Coordinates and dimensions format integers cleanly (`800`) and fractional pixels trimmed to max 3 decimals (`27.125`).
- `FC` tag is optional (`[BFC]`, `[FFC]`, `[GFC]`, `[TFC]`).
- Inline text fragments appear under their container:
  `LineBox [x,y wxh] baseline: B`
  `  TextFrag "text" [x,y wxh]`
- Followed by a blank line and the Stacking Context tree:
  `StackingContext <BoxKind><<tag>> [x,y wxh] z:<auto|int>`
