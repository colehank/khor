# Glisse overlays and menus

The shared `Dialog` API now uses a small state/context adapter. A confirmation renders the actual Glisse `Dialog`; desktop tasks render `Modal`; narrow tasks and action sheets render `Sheet`. The SDK owns the native top layer, surface, opening/closing spring, scroll region, sheet drag, snap and rebound. The unused `useTaskOverlay` controller was removed. `useSheetPan` remains only for the persistent terminal-deck exception below.

Business cancellation, busy/dirty state, nested discard confirmation, form association, accessible title, programmatic autofocus and opener restoration remain in the adapter. The fullscreen native root follows the host's existing `--app-h` keyboard viewport. Panel geometry uses SDK defaults; no internal `--lg-*` properties are configured.

`AppMenu` and `AppContextMenu` forward the actual SDK components. Supported plain action menus now include the pane create menu, workspace/side workspace create and more actions, picker create actions, commit file jumps, key-step actions, My Khor actions/context actions and history-result copy/export.

## Explicit API gaps

These are semantic compatibility paths, not claims that all menu controllers were replaced:

- Glisse Menu has no controlled `open`, custom trigger, checkbox/radio state, group heading or submenu API. Rich settings/permission/model selectors, filters and multi-selects keep their Radix semantic controller. Their content renders actual SDK `Glass`, marked `data-glisse-component="menu-compat"` and `data-glisse-exception="rich-menu-semantics"`.
- FilePage's menu has persistent inline font-size controls. OfficePreview toggles keep the menu open; terminal fonts have grouped options and extra actions. These retain rich compatibility.
- RowMenu retains its non-wrapping anchor and async failure / two-step destructive confirmation behavior. Rejected actions must remain visible. Glisse's action-only ContextMenu closes on selection and wraps its trigger in a div, so substituting it would change those contracts. The retained surface is marked `context-menu-compat`.
- Attachment machine overflow lives in a clipped, measured chip row and needs a disabled trigger during upload. SDK Menu neither portals its card nor exposes trigger-disabled state; that popup retains its portal controller. The same SDK clipping constraint affects menus hosted in clipping navigation containers.
- ContentScope's inline trigger is composed into a content capsule and suppresses focus restoration. This stays on the compatibility menu API.
- The virtual-anchor desktop My Khor facts popup retains its placement/controller (SDK has no anchored Popover API), but now renders actual SDK Glass and SDK action Buttons. Its mobile version is the actual SDK Sheet.
- Glisse has no nonmodal Popover component. Facts popovers keep Radix anchoring/focus with actual SDK Glass, marked `popover-compat` / `nonmodal-popover`.
- `SessionPlaceSheet` is a persistent terminal deck with its own content-sheet controller. Its standalone `DialogOverlay` scrim remains a legacy exception; it is not routed through the task adapter.
- SDK native modal widths, padding and sheet header slots are not public sizing/composition APIs. The migration uses SDK geometry and puts business Back/Cancel/Save actions in its action slot. Wide document/editor arrangements need product visual acceptance at the SDK default width; do not restore internal CSS property overrides to hide this limit.

Rich Radix content portals into `useOverlayPortalContainer()` rather than inert `document.body` when opened inside a native SDK overlay. This is required for visible, interactive listboxes/menus on every native-dialog platform.

## Verification

- `npm run test:types` (direct, no pre-generation)
- `node scripts/check-glisse-overlays.mjs` and `PLAYWRIGHT_BROWSERS_PATH=/Volumes/disk0/Khor/caches/playwright node scripts/check-glisse-overlays.mjs --webkit`: actual Chromium and automated WebKit, desktop and touch, with real application tokens/app/theme CSS. Covers native Dialog/Modal/Sheet, nested dirty confirmation, form submission, radio/checkbox/popover interaction inside native top layer, opener restoration, SDK action Menu, blocked/allowed backdrop, SDK sheet drag dismissal, keyboard viewport bounds, and actual Cmd+K / Escape before and after mounted native dialogs.

Automated WebKit coverage is not a true Safari visual acceptance result. User reports on iPhone Safari iOS 27 (text backing rectangles / rim diffusion grid) remain a separate cross-component compositor issue owned by the integration workstream.
