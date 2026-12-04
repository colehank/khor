# State — 2026-12-04

Status: active. Whole-App Glisse components and motion migration is implemented on `feat/glisse-app` in `/Volumes/disk0/Khor/worktrees/current/khor-glisse-app`, based on `5818c891a67fe7482d34f51ed3d0c47135b4365d`. Latest product integration is `ed59bb745` (covered navigation owner) after the resolved-sampling candidate `ce163835b`. This is an isolated review branch; main merge and formal release are not authorized.

## Implemented

Real SDK controls, navigation, toolbars, scroll viewports, action menus, questions, forms and task sheets replace their former implementations. Shared facades retain business APIs/refs/events while SDK components own material and ordinary motion. Remaining domain surfaces use separate decorative Glass backing where needed; existing content engines and gestures retain their owners. Public theme maps balanced glass, brand and foreground; SDK sizes are 28/32/40. Old CSS press/material/selection faces are excluded from migrated roots. See COVERAGE.md and the three owner reports for explicit API gaps and intentional native/domain exceptions.

The last audit completes quota unit selection, revision and QR surfaces, file error/save notices, key-row add and selection tint, and removes duplicate old faces around SDK controls. Hidden retained content and measurement copies suspend inherited refraction without destroying DOM/editors/scroll; closed attachment details release their optical layer after the exit animation. Inactive terminals cannot present a native modal question over the active pane.

## Validation

Latest direct source types, complete `test:unit`, px and diff checks pass. Integrated source-only `glisse-ui` passed Chromium and automated WebKit for the preceding core; coverage/retained-owner checks now run portably in both engines. The final combined run exposed a test-only React commit race in its last suite; that suite was corrected and passed independently in both engines without weakening its assertions. Production consumer checks cover selection semantics, source gates and actual SDK lens lifecycle. Private actual-App regression at immutable702e69619 covers navigation/settings, file and session switching, GUI model/permission/drafts/attachments, quota plot selection, long history anchors and return-tail, synthetic streaming/Stop/Send and the held session fan. Keyboard cancellation and focus return passed; Safari pointer-open return to BODY is advisory and is not labeled a new regression without baseline evidence.

Mac remains source-only: no gen/build prehooks, Cargo, native install or shared dependency mutation. Root/preview use a private dependency overlay containing patched Glisse1.0.2. Original shared node_modules is unchanged. Source-only immutable Vite builds and browser probes are permitted; native/iPhone acceptance remains separate.

## Native Safari blocker

User platform: iPhone Safari, iOS27. The initial preview appeared to remove text backing rectangles, but the user now reports they have returned. Treat BOTH text rectangles and pixel lattice as unresolved. Refraction-off makes the lattice disappear; keeping refraction but disabling WebGL DITHER does not. Native technical metadata confirms the intended patched shader is actually compiled, ruling out an unpatched cached asset as this comparison's explanation. The current mip prefilter improves a local DPR3 reproduction but is not a complete native fix. The resolved-sampling candidate passed local packaged/reference and optical boundary checks, but the native user reports BOTH defects still present. A foreground compositor-promotion comparison also leaves the rectangles. Explicit high-precision displacement samplers and refraction-off glyph backing are the current native comparisons; no native resolution is claimed. See WEBKIT.md.

## Live preview and deployment

The authenticated fixed `/__glisse_entry` URL on the existing Aliyun host routes to isolated `/glisse/`. Current public progress source is immutable `ed59bb745`; original stable Lab remains5818c891a. Preview worktree `khor-glisse-preview`, loopback selector24998, reverse25098. Private authority for current PID/sites/revision is `glisse-app-assessment/progress-serving.json` under `/Volumes/disk0/Khor/caches/tmp/selected-session-lab.nZtO1K`. No access token belongs in repository docs. Never rebuild a served directory: commit first, build new immutable sites from the clean preview worktree, verify, then switch only the owned selector and retain previous hashed assets. Read-only snapshot workers are unchanged.

Preview-only diagnostic switches are not product settings. Shader/path/geometry metadata contains no conversation text. Optional tiny rendering capture is restricted to a synthetic workspace test scene; a late canvas capture was blank, so it is not treated as useful image evidence. No upstream issue/PR or external message has been sent.

## Next

Finish native optical isolation and text-layer diagnosis; complete portable combined browser checks and bounded performance/accessibility evidence; update the same progress URL with verified immutable batches. Feature branch is pushed through `ed59bb745`, including the covered-navigation follow-up. Keep native visual acceptance open for review. Preserve unrelated user docs in the main checkout, old Lab/API workers, native transparency capability fallback and original shared dependencies. Do not label the full migration complete until native visual issues are accounted for.

Covered navigation follow-up: in the actual App, three connected inert list/header controls still drew behind the narrow GUI screen even after the retained-content gates. `useEdgeSwipe` now exposes only reveal phase transitions; App pauses the fully covered plane and restores inherited optics during reveal,240ms settling and entrance. Chromium/WebKit App evidence shows zero connected inert copies initially, aftersession2→1 and after cancelling a back swipe. Visible-list WebKit scrolling remains a separate risk: a short desktop paired run was54ms→53ms p95 (702 vs e3d), not evidence of smooth native performance.

Installed Playwright WebKit27.2 does not paint CSS backdrop blur in either headed or headless screenshots: a raw CSS blur/none negative control was byte-identical. It can validate optical shader readbacks and behavior, but cannot sign off native CSS backdrop/foreground composition.
