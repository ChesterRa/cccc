# Interface style

Preview is the only interface style. It is entered through `preview.css`, which imports
`previewShell.css`, `previewMessage.css`, `previewDock.css`, `previewContext.css`,
`previewMotion.css` and `previewComposerTray.css` for layout and behaviour, and
`previewTheme.css` last, so the theme wins equal-specificity ties.

- `index.html` sets `data-ui-style="preview"` on `<html>` and `data-lcd-scope` on `<body>`.
  Every rule in the `preview*.css` files starts with `:root[data-ui-style="preview"]`, which
  also covers content portalled into the body.
- The theme defines one set of tokens for dark (`.dark`) and one for light (`:not(.dark)`).
  Component rules read the tokens, so a new surface needs no per-theme rule; check both
  themes when changing a shared surface.
- Markup keeps the class and attribute names of the pixel style this interface once offered
  (`lcd-row`, `lcd-member`, `data-lcd-user`, `--lcd-*` aliases in `previewShell.css`, the
  `lcdMotion` preference). They are hooks only: nothing here draws a pixel look. Icons still
  carry a pixel glyph, hidden by `lcdIcons.css`.
- `lcdMotion.css` holds the motion shared by the members' rings, spinners and reconnect
  dots. `data-lcd-motion="off"` on the root marks both the user's Motion choice and the
  system's reduced-motion setting, so each still form needs one rule.
- `chatMessage.css`, `chatComposer.css` and `markdown.css` hold rules that do not depend on
  the theme.
