# Design system

Reference for contributors who change the window or the Android app. The rules for
words, numbers, icons, movement and approvals, with the reasons, are in
[the design of the 0.2.0 interface](design/INTERFACE_020.md). This page says where
things live and what is checked.

## One look, two apps

The window is drawn with GPUI and the Android app with Jetpack Compose. Both show what
`argentum-view` says, so texts, numbers and states are the same in both. The look comes
from the saved appearance settings, which the owner and the agent change within the same
limits.

| Place | Holds |
| --- | --- |
| `crates/argentum-domain/src/ui.rs` | The themes, every color token, and the limits and contrast checks of the settings |
| `crates/argentum-view/src/palette.rs` | Colors made from others: the light behind the panels, the parts of a chart |
| `crates/argentum-desktop/src/theme.rs` | What the tokens become in the window: panels, glass, shadows, sizes, movement |
| `crates/argentum-phone/src/look.rs` | The same tokens, handed to the Android app |
| `platforms/android/app/src/main/kotlin/com/argentum/Look.kt` | What they become in the Android app |

Use a token, not a color. A color written where it is used does not change with the
theme, and the check below refuses it.

Text contrast is enforced when settings change: primary and secondary text need 4.5:1
against their background, quiet text and the accent 3:1.

## Approvals

The question before a permission has fixed colors of its own: `Trust` in `theme.rs`,
in `look.rs` and in `Look.kt`. Themes and the agent cannot change them. The question
is not part of a module and cannot be turned off.

## Sizes

- Text, corners and space follow three settings: text size, corners and density.
  `size`, `round` and `space` of the theme apply them.
- What is pressed on a phone is at least 48 dp high, which is `TOUCH` in `Kit.kt`.
- Large system letters, landscape, and the longer words of German and Russian are part
  of every change on the phone. In the window it is 100% to 200% and both a dark and a
  light theme.

## Movement

Only work in progress and things that open move. "Reduce motion" turns all of it off.
Controls work the moment they are drawn.

## Order in a reply

A reply is a timeline: what a run does stands where it happened. A finished run folds
under one line, such as "Worked for 2m 5s", and the final answer comes last. See
[Working stream](WORKING_STREAM.md).

## Brand

The source image is `assets/brand/argentum-source.png`. `assets/brand/manifest.json`
lists its hash, the crop, and every file made from it. Do not redraw, tint, stretch or
crop the mark, and do not stand in for it with text.

Marks of providers and model makers are in `crates/argentum-desktop/assets/brands`.
They are shown as they are, in the color of the text beside them.

## Icons

Icons are Lucide drawings with the line width 1.75, in
`crates/argentum-desktop/assets/icons`. The Android app is built with the same files.
`catalog.json` beside them records each one with its SHA-256. An icon has one meaning
in both apps; the meanings are listed in the design. After adding one:

1. Put the file from Lucide in the folder and set `stroke-width` to `1.75`.
2. Name it in `crates/argentum-desktop/src/icons.rs`.
3. Record its SHA-256, taken with line ends of one character, in `catalog.json`.
4. Give it a meaning in the design.

## Checks

Run these from the repository root:

```powershell
pwsh scripts/validate-design-system.ps1
pwsh scripts/validate-icon-system.ps1
```

- `validate-design-system.ps1`: no color outside the theme files, the fixed colors of
  approvals, the least height on a phone, plain characters in texts, and the brand
  files.
- `validate-icon-system.ps1`: every icon is recorded, unchanged, safe and used.

How to draw every state of the window as pictures is in
[Interface modules](UI_MODULES.md).
