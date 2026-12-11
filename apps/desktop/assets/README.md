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

- `fonts/Inter.ttf` is the unmodified [Inter 4.001 variable font](https://github.com/anomalyco/opencode/blob/4aa05f64a89790148573a211c9c23e30afc95a2f/packages/ui/src/assets/fonts/Inter.ttf).
- `fonts/OpenMono-Regular.ttf` and `fonts/OpenMono-Bold.ttf` use the
  [OpenMono 1.001 app build](https://github.com/anomalyco/opencode/tree/4aa05f64a89790148573a211c9c23e30afc95a2f/services/site/src/docs/assets/fonts)
  (family `OpenMono Nerd`). It disables ligatures and keeps arrows and other
  terminal symbols one cell wide. The WOFF2 files were unpacked with fontTools
  4.69.1 (`TTFont(path, recalcTimestamp=False)`, set `flavor = None`, then save as TTF).

Both families are distributed under the [SIL Open Font License 1.1](../THIRD_PARTY_NOTICES.md#inter-and-openmono).
