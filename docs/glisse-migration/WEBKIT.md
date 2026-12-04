# WebKit optical sampling and foreground composition

User evidence: iPhone Safari on iOS27 shows a pixel lattice in refracted glass and local opaque backing behind foreground words. The latter occurs in both GUI composing controls and unselected bottom navigation labels (IMG_5835.jpeg / IMG_5836.jpeg). They are separate acceptance items. Foreground computed backgrounds being transparent does not establish correct native composition.

## Bounded dependency correction

Published Glisse1.0.2 uses two separable Gaussian passes with17 taps separated by0.375 standard deviations. At6 CSS-pixel blur and DPR3, the source samples are6.75 device pixels apart. A standalone automated WebKit reproduction shows high-frequency lattice aliasing without Khor styles. Chromium's live-backdrop path differs.

The first correction generated and sampled input mip chains for those passes. It reduced local lattice energy, but native feedback still showed the grid. The revised correction resolves ordinary blur at base texel density: a Gaussian truncated at3 standard deviations combines adjacent texel weights with hardware linear interpolation. It has a fixed maximum of72 texels per side, applied only for standard deviation≤24 device pixels. The balanced6px/DPR3 case uses55 texture reads per pass and no mip generation. Wider blur uses the bounded17-tap mip-prefilter fallback. The same two passes, three8-bit targets, renderer, public props, shape, tint and spring ownership remain. No new runtime dependency or rendering engine is added.

For ordinary blur, removing two target mip chains uses about18% less of that three-target texture pool than the first correction. This is a pool-storage estimate, not total page GPU memory or a native performance guarantee. A float-target alternative was researched privately but is not shipped.

`apps/gui/scripts/glisse-prefilter.mjs` restricts the change to exact published1.0.2 ESM/CJS hashes, validates both files before writing, is idempotent and fails closed on unknown version/content. It can upgrade the exact previous Khor patch. Postinstall applies it and Vite independently verifies it; installs with `--ignore-scripts` must run the patch explicitly. The original shared node_modules is untouched; root/preview use a private dependency overlay. Upstream MIT notices remain. Review or remove the patch on the next SDK update; no upstream issue or PR has been sent.

## Local evidence and limits

`npm run glisse-optics` compares actual pinned upstream and patched bundles, checks install guards/idempotence and both entry points, and renders DPR1/2/3, changing backgrounds, odd target sizes and crossing the resolved/wide-blur boundary. In the updated DPR3 run, rim high-frequency energy changed1.2854→0.0988 (about92% lower); short moving-lens frame p95 remained11ms. This does not measure iPhone thermal behavior.

Private packaged WebKit probes compare against a converged257-tap float reference. Premultiplied RGB RMSE for the rectangle is0.239 rather than2.492 with the first mip correction; stripe and text-circle examples also improve. This guards against merely hiding grid energy through excessive blur. Exact packaged output matches the exploratory candidate. Evidence is under `/Volumes/disk0/Khor/caches/tmp/glisse-controls-lattice-20261204` and the task's private assessment directory.

## Native acceptance remains open

The user initially reported text rectangles gone on b231b2355, then reported them again on702e69619 in GUI and navigation. Both native acceptance items are open. Refraction-off clears the lattice; disabling only WebGL DITHER does not. Native technical telemetry confirms the intended mip-prefilter shader was compiled, ruling out an unpatched cached asset in that comparison. The native user also reports both defects still present with the revised resolved-sampling candidate. A separate foreground translateZ promotion comparison does not remove the backing.

GUI foreground/backing and navigation material components are unchanged between those two preview revisions. Their background source excludes the foreground glass owner; unselected labels are affected too. No direct code regression or selected-label-copy cause has been established. Foreground layer composition needs a separate native A/B; do not represent the sampling correction as a proven fix for glyph backing.

Current precision comparison: the DOM BEND/FINISH shaders leave the floating-point `field` sampler unqualified despite RGBA16F storage. Sampler precision is independent of the default float precision; the specification defaults sampler2D to lowp and ties texture return precision to its sampler ([GLSL ES3.00](https://registry.khronos.org/OpenGL/specs/es/3.0/GLSL_ES_Specification_3.00.pdf)). A private highp-field-only candidate changes exactly two declarations, compiles and reverses byte-exactly, and has identical desktop output on a GPU reporting23-bit precision for all float qualifiers. The native comparison is pending; this is not a confirmed cause or a product change.

Automation limitation: raw CSS striped-background blur/none controls produce byte-identical screenshots in the installed Playwright WebKit27.2, in both headed and headless modes. This render environment cannot certify native backdrop-filter or text composition. Private synchronous GL/2D capture is validated on standalone nonzero output; a first native startup capture was all-zero and is not treated as meaningful pixel evidence. The preview diagnostic now retries startup and separates metadata from larger image transport.
