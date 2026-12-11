# Desktop assets

## Home artwork

By default, Home uses `black-hole-ascii.png` in dark mode and `clouds-sunlit-ascii.png`
in light mode. Both are 2000×1122 images derived from the supplied artwork. The clouds use
an ivory background and blue-grey characters, with light-background glyph density to keep
the sunlit highlights pale.

Additional selectable Home backgrounds in `home/backgrounds/` are 2000×1125 ASCII-style
classical landscapes curated from Alim Joldaspayev (`@alimdesigner_`).

The desktop embeds the assets and loads only the active Home background at full size.
Appearance uses cached 168px thumbnails decoded by Rune's image worker.

## Fonts

`fonts/Geist.ttf` and `fonts/GeistMono.ttf` are the unmodified variable weight fonts
from [Geist v1.10.0](https://github.com/vercel/geist-font/tree/v1.10.0/fonts),
distributed under the [SIL Open Font License 1.1](../THIRD_PARTY_NOTICES.md#geist-and-geist-mono).
