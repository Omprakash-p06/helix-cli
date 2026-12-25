# Helix CLI artwork

![Helix CLI](social.png)

Choose by the **display size**. A 16 CSS pixel icon on a high-density display should still use the 16 px SVG. Keep the intrinsic aspect ratio and avoid fractional CSS positions at small sizes.

| Placement | File |
| --- | --- |
| Browser tab | [favicon.svg](favicon.svg) or [favicon.ico](favicon.ico) with 16, 32 and 48 px layers |
| Windows application | [helix.ico](helix.ico) with ten sizes from 16 through 256 px |
| App launcher or avatar | [app/](app/) contains rounded tiles in SVG and PNG from 16 through 1024 px |
| Inline icon | [inline/](inline/) contains dark, light and monochrome versions at 16, 20, 24 and 32 px |
| Large transparent mark | [Dark surface](mark-dark.svg), [light surface](mark-light.svg), [single ink](mark-mono.svg), [black print](mark-print.svg) or [16-color palette on black](mark-terminal.svg) |
| Full wordmark | [Dark surface](lockup-dark.svg), [light surface](lockup-light.svg) or [monochrome](lockup-mono.svg) |
| 20 px documentation header | [Dark surface](docs-dark.svg), [light surface](docs-light.svg) or [monochrome](docs-mono.svg) |
| Social preview | [1280 x 640 PNG](social.png) or [SVG](social.svg) |
| Terminal and installer | [Plain](terminal/plain.txt), [ASCII](terminal/ascii.txt), [compact](terminal/compact.txt), [ANSI bright cyan](terminal/cyan.ansi) and [truecolor](terminal/mint.ansi) |

At 16 and 20 px the mark becomes a broken-bar H. At 24 px and above it uses two woven strands with three detached rungs. The crossing gaps are transparent. Keep a strand width of clear space around the standalone symbol. For a dark background use Terminal Void (#0A0E14). The mono SVGs inherit currentColor when inlined and default to black as external images.

The terminal files are samples for version 2.2.0. Substitute the running version when integrating. Use plain text when NO_COLOR is set, and ASCII when Unicode is unavailable.

Lettering uses outlined [Space Grotesk](https://github.com/google/fonts/tree/main/ofl/spacegrotesk) with a custom woven x. No font installation, scripts, linked images or external stylesheets are needed. The social card uses the supplied tagline. Check deployment privacy settings before publishing since optional web research sends queries to an external service.
