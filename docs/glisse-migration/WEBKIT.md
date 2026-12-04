# WebKit high-DPR rim sampling

The user reported opaque text rectangles and a pixel lattice in iPhone Safari on iOS27. These are separate acceptance items. The lattice reproduces with stock Glisse1.0.2 alone, without Khor styles, in automated WebKit with devicePixelRatio3. Foreground text in the real App probe has a transparent computed background; that alone cannot certify the native Safari compositor or resolve the text rectangle report.

## Bounded dependency fix

Glisse's drawn DOM-lens path uses two separable Gaussian passes with17 taps, each separated by0.375 standard deviations. With the shared6 CSS-pixel blur at DPR3, adjacent taps are6.75 device pixels apart. Fine glyphs alias into a lattice. The Chromium live-backdrop path is different.

`apps/gui/scripts/glisse-prefilter.mjs` adds a mip prefilter to each of those two existing passes and explicitly samples the suitable mip level. Both render-target writes regenerate their mip chain. It keeps the existing renderer,17 taps, public props, tint, foreground, centre material, shape and spring ownership. It adds no runtime dependency. Two of three intermediate targets gain mip chains (approximately22% extra storage for that target pool; total page GPU memory is not measured by this estimate).

The patch is restricted to the published1.0.2 ESM/CJS entry points and validates exact input/output hashes. It validates both files before writing, is idempotent, and fails closed on an unknown package/version. Normal npm installation runs it through postinstall. Vite configuration verifies the result even when installation used `--ignore-scripts`; it never silently builds the unpatched package. Such installs must explicitly run `node scripts/glisse-prefilter.mjs` before building.

Local verification uses a private dependency overlay at the task's cache directory. The original shared node_modules is untouched. Upstream MIT notices remain in the package. Review or remove this patch on the next SDK update; this document does not imply an upstream issue or PR has been sent.

## Evidence and limits

`npm run glisse-optics` compares the actual pinned upstream bundle with the patched bundle. It checks install/version/content guards, both entry points, DPR1/2/3, fresh backgrounds, odd-size targets, and actual rendered rim pixels. The DPR3 rim's high-frequency energy fell from1.2854 to0.2759 in the first run (about79%). The local moving-lens frame p95 was11ms in both variants; this is a short desktop WebKit probe, not an iPhone GPU/thermal benchmark. Screenshots and evidence are under `/Volumes/disk0/Khor/caches/tmp/glisse-prefilter`.

Native feedback on the authenticated b231b2355 preview: the user confirms the text rectangles are gone on iPhone Safari iOS27. A residual pixel lattice remains; the documented public refraction=off comparison makes it disappear. Thus the bounded DOM blur correction is useful but does not fully resolve the native optical artifact. Remaining refraction paths are being isolated; automated interaction passes are not presented as native visual acceptance.
