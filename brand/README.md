# App Name — logo kit

**The mark: Sail pointer.** A pointer with a precise 45° tip, aimed along the diagonal. Its back edge is one circular arc instead of the usual notch, so the curve of motion is built into the pointer itself (a sail catching air). It is one solid shape: no gaps to close up, no strokes, no fine detail.

> "App Name" is a placeholder wordmark. Send the real name and every lockup is regenerated in the same type and spacing.

## Files

| Folder | What | Use for |
|---|---|---|
| `symbol/` | Symbol in gradient, blue, black, white (SVG + 1024 px PNG) | Anywhere the mark stands alone |
| `app-icon/` | Squircle icon: gradient, solid blue, white-on-black, black-on-white | Previews, decks, website |
| `app-icon/ios/` | `ios-light-1024.png`, `ios-dark-1024.png`, `ios-tinted-1024.png` | Xcode asset catalog (square, full bleed — iOS applies the mask) |
| `app-icon/android/` | Adaptive foreground / background / monochrome (SVG) + `res/` VectorDrawables + `play-store-512.png` | Drop `res/` into the app module; `mipmap-anydpi-v26/ic_launcher.xml` wires all three layers incl. themed icons |
| `lockup/` | Horizontal lockup: colour, colour-on-dark, black, white, blue | Website header, store listing, docs |
| `web/` | `favicon.svg`, `favicon.ico`, 16/32/48/192/512 PNGs, `apple-touch-icon.png` | Website |

## Colour

| Name | HEX | RGB | Notes |
|---|---|---|---|
| Electric Blue | `#3B5BFF` | 59 91 255 | Primary; one-colour version. White text on it: 5.1 : 1 (AA) |
| Violet | `#7B4DFF` | 123 77 255 | Gradient end. White on it: 4.8 : 1 (AA) |
| Ink | `#0D0E14` | 13 14 20 | Wordmark and black version |
| Paper | `#FFFFFF` | 255 255 255 | Mark on colour |

**Signal gradient:** Electric Blue → Violet at 135° (top-left to bottom-right), so the pointer always aims into the light end. Use the gradient on the icon tile or on the symbol, not on the wordmark.

## Rules

- **Clear space:** keep free space around the lockup at least ½ the symbol's height on every side (the files already include it).
- **Minimum size:** symbol 12 px / 4 mm; lockup 80 px / 25 mm wide.
- **Backgrounds:** colour lockup on white or light grey; colour-on-dark on Ink or near-black; white version on Electric Blue, photos or any mid/dark colour; black version for one-colour print.
- **Don't:** rotate the pointer (the 45° diagonal stance is part of the mark), outline it, add shadows/glows/3D, change the gradient direction, recolour the wordmark in the gradient, or re-typeset the name in a different font.

## Type

Wordmark: **Inter Display Medium**, tracking −1.5 %, converted to outlines (no font needed to use the files). Inter is licensed under the SIL Open Font License, which permits logo use. For UI and marketing text pair it with Inter.

## Notes

- All artwork is pure vector: true circular arcs and straight lines, filled shapes only, no text objects.
- Before launch, run a professional trademark search and a reverse image search on the symbol; simple pointer shapes are common, and no design tool can guarantee clearance.
