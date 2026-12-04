# State — 2026-12-04

Latest Lab feedback: **visual/design acceptance has not passed**. The HIG and UI/UX audit found excessive individual glass controls, lost shared toolbar materials, changed size contracts, inconsistent icon scale, touch-target regression and reproducible content-toolbar overlap at intermediate widths. See [HIG-AUDIT.md](HIG-AUDIT.md) for evidence, visual-balance principles and the proposed correction order. This audit changes documentation only; the running Lab remains product928a5d98c. Earlier implementation/testing results below describe component and behavior coverage, not approval of the visual design.

Hierarchy correction implementation: shared App/AI Button semantics now keep ordinary/ghost content actions out of the optical layer, including copy/favorite/disclosure/tab-add and composer plus/model/permission. Prominent/standalone controls retain SDK motion/loading; actual shared capsules own one Glass with quiet children. Main control geometry22/28/32 and glass36/44, tab lip12, explicit icon slots, touch44 and compact task actions are restored via a bounded wrapper adapter. Main gradient/conic edges, balanced tint/blur and default refraction remain. Tooltip text uses standard material and retains its native top-layer/suppression owner.

Content toolbars adapt to their own width: compact source menu, shared address/back/reload group, and a full-width address row in very narrow panes. The new actual-App `glisse-hierarchy` gate fails baseline928a5d98c in all four widths, then passes8 Chromium/WebKit cases on the working candidate at390/760/980/1280, with quiet copy/permission/model/add/tab-add, shared material, icon/control/touch geometry, drafts and no intersecting/escaped toolbar targets. First visual review confirms restored group silhouettes and reduced edge density. Full unit, integrated glisse-ui, direct types,260-token boot, px/icons/tokens and pinned prefilter checks have passed during this correction; final immutable-source/App validation and serving receipt follow below. These results do not close the separate native optical/performance limits.

Status: the whole-App **component and motion migration is implemented; Lab review now requires design and geometry corrections** on `feat/glisse-app`. Cross-platform refraction visual acceptance remains open; this is not a completed release or main merge. Base5818c891a, current product source928a5d98c640efd2fa19109f79d02b348e85f7c8.

## Implementation

All applicable SDK component families are used by production callers: controls, fields, choices, progress, navigation, toolbars, ScrollArea, menus, Dialog/Modal/Sheet and Sidebar. The final audit adds actual controlled Sidebar/parts, ordinary configuration Selects, model/permission Buttons, content-source and side-seat Menus, nested menu Glass, persistent content-sheet backing, attachment retry/remove, process expansion, notification close and tooltip material. Sidebar reuses the persisted width/open state and existing portal seat; collapsed content is inert, hidden from accessibility and optically paused. Clipped sidebar menus alone retain the existing portalled controller.

Remaining domain controllers have specific public API/lifetime gaps, documented in COVERAGE.md and owner reports. Native textarea/content engines, rich/multiple/literal choices, closable/reorderable tabs, nonmodal facts/tooltips and native page-sheet pan lifetimes retain their semantics. Applicable floating surfaces use actual SDK Glass. No component was added solely as an unused export. SDK sizing/motion and public theme properties replace ordinary old surfaces/press transforms.

## Verification

Final direct types and complete `test:unit` pass. The integrated source-only `glisse-ui` command passes; final WebKit overlays and native-capability navigation also pass. Coverage includes desktop/touch semantics, IME, form/ref behavior, native top-layer nested menus/tooltips, cancellation/focus, persistent drafts/scroll and hidden lens ownership. A real SSR unit failure caused by the tooltip's native-bootstrap dependency was fixed by isolating the existing capability subscription; the complete unit command was rerun successfully.

The component-migration App candidate11a077482 has31/31 core cases passing in Chromium/automated WebKit,1280/390: settings keyboard focus/dirty tasks, GUI draft/model/permission/attachments, machine/workspace/file navigation, long history anchors, streaming Stop/Send, navigation, quota plots and touch session fan. Pointer-open WebKit task close returns BODY, matching the previously recorded702 advisory; keyboard-open focus return passes all four cases. Private final-summary.json preserves the pointer observations rather than treating them as a new regression or hiding them.

The native-bridge content-toolbar gate cannot start because this source-only checkout has no target/debug/bridge. No local native build was attempted. The changed production content controls/persistent owners pass the source-only overlay fixture in both engines. Native PTY/webview, phone keyboard, compositor and performance acceptance remain distinct. Full native/Quality checks are still required before merging.

Mac remained source-only: no gen/build prehooks, Cargo, native compilation/install or shared dependency mutation. Private patched Glisse1.0.2 is verified. Original shared node_modules and unrelated main-checkout changes remain intact.

## Native optical limitation

User iPhone Safari iOS27 still shows text backing rectangles and a pixel lattice with refraction. Refraction-off clears both in the user's comparison; canvas-only hiding clears text backing. DITHER-off, foreground promotion, highp field samplers and preserved drawing buffer did not fix them. These results isolate the painted refraction canvas contribution without proving a specific driver cause. See WEBKIT.md. A final headless Chromium attachment-transition screenshot also has colored fringe; do not infer universal Chrome optical acceptance.

User follow-up authorizes applying the balanced material without edge enhancement: App retains refraction by default, preserving SDK controls,6px blur, tint, baseline rim and motion. Rim intensity returns to.3/.13 and legacy CSS edges return to their pre-enhancement form. Only explicit Lab `refraction=off` disables bending. The native artifact remains unresolved; disabling refraction is not the requested default. Automated WebKit here does not paint CSS backdrop blur and cannot certify native optical appearance. Earlier visible-list53ms p95 is not a smoothness acceptance; proven hidden/covered work has been removed, but native performance remains to be assessed.

## Live Lab and handoff

Fixed authenticated Aliyun `/__glisse_entry` now serves immutable product928a5d98c through `/glisse/`. Original stable Lab remains5818c891a and read-only snapshot workers are unchanged. Current selector/PID/sites are recorded in private `glisse-app-assessment/progress-serving.json` under `/Volumes/disk0/Khor/caches/tmp/selected-session-lab.nZtO1K`; never put its access token in versioned docs. Previous hashed assets remain available. The authenticated entry continues to support the stable review link; the product source retains refraction with balanced tint and original rim by default.

Lab review route: LAB.md. User reviews the whole App next; address that feedback and native optical/performance limits before any main merge/release. No further permission is needed for already-authorized isolated feature fixes, tests and Lab updates. Main merge/release and upstream messaging have not been performed.

## Balanced material follow-up

The user explicitly applied balanced glass and cancelled edge enhancement. Source0a3439e6e preserves6px blur and.3675/.42 tint; baseline rim is.3/.13 with original CSS edges. The user corrected the previous misinterpretation: refraction stays on in the shared App entry; only explicit Lab off disables it. Lab comparison initially selects original edges; the enhanced rim remains an opt-in comparison.

Direct types,260-token boot consistency and px checks pass. Eight actual App cases (Chromium/WebKit ×light/dark ×default/explicit on) pass tint/rim/mode, retained draft/DOM/geometry and zero drawn canvases for the stable default. Explicit-on mode is only a technical branch check, not native optical acceptance. Public revision/auth/deep-link verification preserves the original stable Lab.

The broader palette gate is not green: after correcting selectors to address accessible SDK controls instead of optical copies, it reports pre-existing SDK filled-label and focus-colour mapping differences, then times out waiting for a fixture unread marker. Brand/foreground/focus tokens and SDK Button code are unchanged by this material follow-up. No contrast threshold or assertion was weakened; logs are retained as balanced-palette.log. These broader theme/fixture gaps remain follow-up work and are not presented as a passing palette suite.

Correction: the prior0a3439e6e default-off policy was an assistant mistake. User intent is balanced material + refraction + SDK motion, with only enhanced rim lighting cancelled. Source and preview must both default on. Previous8-case material evidence belongs to that superseded default-off revision; the corrected default is verified separately.

Corrected-policy verification:8 App cases pass in Chromium/WebKit, light/dark, default-on and explicit Lab-off, retaining6px tint, baseline rim and draft/geometry. Public verification additionally asserts default refraction on. Native visual defects remain separate; no fallback-off default is authorized.

## Current main edge follow-up

User requests the edge appearance from current main7ab124171106 on the new glass. Reuse its ordinary gradient hairline/inset/shadow and selected conic rim, preserving balanced6px/.3675/.42 material, default refraction and SDK motion. The bounded pinned-SDK CSS skin uses existing pseudo-elements without new DOM, observers or drawing loops; SDK rim lighting is zero to avoid a second edge, not to disable bending. Native frosting, lens tint/hover and button press lighting keep their owners. Enhanced Lab edges remain opt-in.

Targeted production composer/business and navigation suites pass in Chromium and WebKit (desktop/touch, native capability fallback, retained editor and scrolling). Sixteen actual-App material/navigation cases pass across light/dark and narrow/wide: rendered masked ordinary and conic selected edges, preserved SDK tint layer, balanced body, default-on/explicit-off refraction and retained draft/geometry. Screenshots inspected. Earlier palette/native visual limitations above remain unresolved.

Live Lab now serves immutable source928a5d98c on the same authenticated Aliyun entry. Public verification passes exact revision, actual mobile App, default retained refraction, explicit-off comparison and original stable Lab isolation. Boot/token consistency, px and pinned prefilter checks pass. Feature branch pushed; no main merge or release performed.
