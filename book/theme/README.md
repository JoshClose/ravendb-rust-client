# Documentation theme

The mdBook theme of this project's documentation site.

| File | What |
|---|---|
| `index.hbs` | The page template; it replaces mdBook's. |
| `book.js` | The page script; it replaces mdBook's. |
| `version-menu.js` | The menu that switches between RavenDB lines, and the unsupported-line callout. |
| `favicon.svg` | The site icon. |
| `site.css`, `highlight.js`, `elements.js`, `fonts/` | Generated from `book/tailwind` by `cargo xtask docs theme`; `cargo xtask docs check` fails when they are stale. Don't edit them. |

The styles live in `book/tailwind/site.css`. Tailwind builds `site.css` from it, scanning
`index.hbs`, `book.js` and `version-menu.js` for class names, so a class used only in
another file never reaches the site.

## License

The layout and components derive from [Tailwind Plus](https://tailwindcss.com/plus): the
Syntax documentation template, Application UI blocks, and the Tailwind Plus Elements
library in `elements.js`, which provides the dropdown menus and the navigation drawer.
They are used under the Tailwind Plus license held by the project's maintainer, which
allows them in this open-source project's documentation site. The license does not allow
redistributing them on their own, so this theme is **not** covered by the project's MIT
license and is not offered as a reusable mdBook theme. Don't copy it into another project.

The Recursive font is under the SIL Open Font License 1.1 (`fonts/OFL.txt`); highlight.js
is under the BSD 3-Clause license.
