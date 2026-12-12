# Style guide

The project's visual identity: two logos, three colours and one typeface. Everything
visual follows it: the docs site, the README, diagrams, social cards, slides and any image
made for the project. Use the files and values here; don't redraw a logo or invent a colour.

## Logos

There are two: the **logo** and the **mark**. They live in [`book/src/brand/`](../book/src/brand/), which
the guide also publishes at `/brand/`. The SVGs are the masters: scale them, never redraw
or re-type them.

### The logo

"Rust" in RavenDB's wordmark letters, with the raven's head in the R, over the crate's name
`ravendb-client`. It is the primary logo: use it wherever there is room for it, such as the
top of the guide, the README, social cards and title slides.

| File | Use |
|---|---|
| `logo.svg` | On white or light backgrounds. Raven black, rust eye and subline. |
| `logo-dark.svg` | On raven black or other dark backgrounds. White, rust-400 eye and subline. |
| `logo-black.svg` | One colour, black: print, engraving, fax-like reproduction. |
| `logo-white.svg` | One colour, white: on a photo or a brand-coloured background. |

### The mark

The raven R inside a ring of 32 pointed teeth. Use it where the logo doesn't fit: the
favicon, the site header, avatars, app icons and anywhere under the logo's minimum size.

| File | Use |
|---|---|
| `mark.svg`, `mark-dark.svg` | Light and dark backgrounds, as for the logo. |
| `mark-black.svg`, `mark-white.svg` | One colour. |
| `mark-app.svg` | White mark on a raven black rounded square: avatars, social and app icons. |
| `book/theme/favicon.svg` | The favicon; it turns white when the browser is in dark mode. |

The site's header draws the mark from an inline `<symbol id="rdb-mark">` in
`book/theme/index.hbs`. The symbol's ink follows `currentColor` and its eye follows
`--rdb-mark-eye`, which `.rdb-mark` in `book/tailwind/site.css` sets.

### Using them

- **Clear space.** The files include a small margin. Keep at least another 1/8 of the
  logo's height (or the mark's width) free of text and edges around it.
- **Minimum size.** The logo is at least 160 px wide, where the subline is still
  readable. Below that, use the mark. The mark works down to 16 px.
- **Colours.** The ink is raven black or white; the eye, and the logo's subline, are rust.
  The only other option is a one-colour file.
- Don't recolour the logos, and in particular don't make them RavenDB blue: a blue logo
  would read as RavenDB's own.
- Don't stretch, rotate, outline or shadow them, or put them on a busy photo.
- Don't re-type the wordmark or the subline, or change their spacing.
- Don't set the logos next to RavenDB's logo or the Rust logo, as if they were a group.
- Keep the project's "unofficial" note near the logo wherever it introduces the project.

## Colour

Three colours: **raven black**, **rust** and **RavenDB blue**. Each has a scale from 50
(lightest) to 950, defined as Tailwind theme colours in `book/tailwind/site.css`
(`--color-raven-*`, `--color-rust-*`, `--color-blue-*`). Pick from the scales; don't add
other hues. The only exception is the code token colours below.

| | Raven | Rust | Blue |
|---|---|---|---|
| 50 | `#f4f7f8` | `#fdf4ef` | `#eff6fe` |
| 100 | `#e7eef0` | `#fbe5d8` | `#dbeafd` |
| 200 | `#d3dde1` | `#f6c7ad` | `#bfdbfb` |
| 300 | `#b3c2c8` | `#f0a27a` | `#93c4f7` |
| 400 | `#8a9ea6` | `#e8794a` | `#61a7f1` |
| 500 | `#5f757e` | `#d65a24` | **`#388ee9`** |
| 600 | `#50646c` | **`#b7410e`** | `#2271d4` |
| 700 | `#3e4f56` | `#943410` | `#1c5cb0` |
| 800 | `#26343a` | `#772c12` | `#1c4d8f` |
| 900 | `#172328` | `#622612` | `#1c4272` |
| 925 | **`#121c21`** | | |
| 950 | `#0c1417` | `#361107` | `#152a47` |

The bold values are the brand colours: raven black (raven-925), rust (rust-600) and
RavenDB blue (blue-500).

### Roles

- **Raven** is the page: text, surfaces, borders, the logo's ink. A cool blue-grey, like a
  raven's feathers. Raven-925 is the dark-mode background.
- **Rust** is the brand, and says *you are here* or *follow this*: the logo's eye, the current
  chapter and table-of-contents entry, links and their underlines, the selected option in a
  menu, the skip link.
- **Blue** is RavenDB's colour, and says *notice this*: notes and callouts, focus rings, text
  selection, search matches, the "Latest" version badge.

Don't use rust and blue for the same job on one page. Use rust sparingly: it marks one
thing per area, so it should never fill a large surface.

### Contrast

Text meets WCAG AA (4.5:1) in both modes:

| Use | Light mode, on white | Dark mode, on raven-925 |
|---|---|---|
| Body text | raven-700, 8.5:1 | raven-300, 9.4:1 |
| Secondary text | raven-500, 4.9:1 | raven-400, 6.2:1 |
| Rust text and links | rust-600, 5.6:1 | rust-300, 8.4:1 |
| Blue text | blue-700, 6.5:1 | blue-300, 9.5:1 |

Blue-500 is 3.4:1 on white: use it for fills, rings and icons, not for small text. White
text on a rust-600 button is 5.6:1.

## Typography

One family: [Recursive](https://www.recursive.design/), a variable font under the SIL Open
Font License, self-hosted in `book/theme/fonts/`.

- **Recursive Sans** (`MONO 0`) for prose, headings and interface text. Headings are
  semibold (600).
- **Recursive Mono** (`MONO 1`) for code, both inline and in blocks.
- The logo's subline is Recursive SemiBold, outlined into the SVG.

The "Rust" wordmark is artwork, not a font: never set it in type.

## Code

Code panels follow the page: light in light mode, dark in dark mode.

- **Light:** a raven-50 panel with a 1 px raven-900 ring at 7.5% opacity, and no shadow.
- **Dark:** raven-800 at 60% over the page, with a raven-300 ring at 10% opacity.
- Both have a 40 px strip at the top that names the language (Rust, Cargo.toml, Shell…),
  plus a copy button on the right.

Token colours, with their contrast on each panel:

| Token | Light | Dark |
|---|---|---|
| Text | `#172328`, 14.9:1 | `#d3e0e4`, 10.9:1 |
| Comments | `#5b7079`, 4.8:1 | `#7c97a0`, 4.8:1 |
| Keywords | `#943410` (rust-700), 7.1:1 | `#f0a27a` (rust-300), 7.1:1 |
| Types | `#0b6b72`, 5.8:1 | `#6fd3c8`, 8.3:1 |
| Functions | `#1c5cb0` (blue-700), 6.1:1 | `#93c4f7` (blue-300), 8.0:1 |
| Strings | `#3d6b14`, 5.9:1 | `#e4c785`, 9.0:1 |
| Numbers, literals | `#8a3fb0`, 5.7:1 | `#c3a5ff`, 7.1:1 |
| Attributes, macros | `#7a5800`, 6.1:1 | `#a3d88f`, 8.9:1 |
| Punctuation | `#5b7079`, 4.8:1 | `#9fb3b9`, 6.7:1 |

Keywords are rust and functions are blue, so the brand shows even in code. They are the
`--color-code-*` variables in `site.css`: the light values in `@theme`, and the dark values
under `.dark`.

## On the site

- The theme's tokens and components are in `book/tailwind/site.css`. After changing them,
  run `cargo xtask docs theme` and commit the rebuilt `book/theme/site.css`.
- Tailwind's `dark:` variant can't style `::before` or `::after`: it appends
  `:where(.dark …)` after the pseudo-element, which browsers reject. Write those rules
  as `.dark … ::before` instead.
- The introduction page shows the logo, with one image for each theme (`.rdb-logo`).

## Where the logos come from

The logos aren't original work.

- **The R and the u** are RavenDB's own letterforms. They were traced from the RavenDB
  wordmark on Wikimedia Commons ([File:Logo-blue_Ravendb.png][commons]), which is credited
  to ravendb.com and listed as CC BY 2.5. The u is the wordmark's n turned upside down.
  "RavenDB" and its logo are trademarks of RavenDB Ltd.; the copyright licence doesn't
  cover trademark use. **Ask RavenDB Ltd. before using these logos outside this
  repository**, for example on crates.io, in social media or in talks. Their consent may
  also be needed before the first release.
- **The s and t** are outlines of Segoe UI Black, a Microsoft font, chosen to match the
  wordmark's weight. Microsoft's licence for the font governs those outlines. If that is a
  problem, redraw the two letters or take them from an OFL font.
- **The cog** was drawn for this project in the manner of the Rust logo's pointed teeth.
  It is not the Rust logo, which is a trademark of the Rust Foundation, but it alludes to
  it: check the Foundation's trademark policy before using it more widely.
- **The subline** is Recursive (SIL OFL 1.1), whose licence allows outlining it in a logo.

[commons]: https://commons.wikimedia.org/wiki/File:Logo-blue_Ravendb.png
