# Component and motion coverage

Counts from `node apps/gui/scripts/glisse-inventory.mjs --json` are static JSX call sites, not visible widgets. Shared facades render real SDK components. Presence of an unused export is not treated as adoption. Detailed interface gaps and focused evidence are in CONTROLS.md, NAVIGATION.md, OVERLAYS.md and WEBKIT.md.

| SDK family | Production use / ownership |
| --- | --- |
| Glass | Compound address fields, rich completion surfaces, attachment previews, domain overlays and app backing. Foreground/editor ownership stays outside the backing where needed. |
| Button | Shared App/AI action facades, circles/items, composer send/stop/plus, menus and confirmation actions. SDK owns press/stretch/loading/width transitions. |
| Input / SearchField | Forms and actual list/content/import/code/terminal searches; native refs, IME and validation retained. SDK owns field material and supported clearing. |
| Switch / Checkbox | Settings and agent boolean questions; delete/remove preferences. SDK owns checked/drag feedback. |
| Slider / Stepper | Settings ranges and ordered numeric-choice configuration, including nonnumeric off endpoints. SDK owns range/step interaction. |
| SegmentedControl / RadioGroup | Existing segmented choices, content scope and plot axes; disabled-item groups use real SDK RadioGroup because the segmented lens has no disabled-item API. |
| Select / Combobox | Authentication choice prompts use native-system SDK Select; plain provider/draft entity searches use SDK Combobox. Rich/literal/multi/async preview fields keep their stable controller on SDK Input/Glass. |
| Progress / Spinner | OSC status, delayed region loading, file handoff and machine-message byte transfers. Domain metrics/charts remain visualizations. |
| TabBar | App navigation on desktop and mobile, including repeat-click selection behavior. SDK owns the selection lens and springs. |
| Toolbar / ToolbarTitle | Shared control groups, content toolbars, page/history headers. Rich custom slots keep actual business elements. |
| ScrollArea | Real list/browser scroll viewports; TanStack observes the actual SDK scroll element. It does not virtualize or replace xterm/CodeMirror. |
| Menu / ContextMenu | Supported plain action menus and context actions. SDK owns opening, selection and closing. Rich checked/grouped/async actions retain semantic controllers on SDK Glass where the public API cannot express them. |
| Dialog / Modal / Sheet | Questions, form tasks and responsive selection tasks use native SDK top-layer components and motion. Business cancellation, draft discard, nested choices, focus return and keyboard viewport policy remain explicit. |
| Sidebar | Not forced over the existing persisted resizable/mounted-pane owner. SDK Sidebar's clipping and nonportalled Menu API cannot preserve this shell without a second layout owner. Documented integration gap. |

## Deliberate native and domain cases

- Rich entity/result/file-tree/machine rows, inline prose links, disclosure rows, turn rail navigation, document thumbnails and data-table cells remain semantic content interactions. A fixed-height glass push button is not an equivalent list/table renderer.
- OS file/color pickers, native Sequoia transparent-window material, browser native selection and content engines remain their existing owners.
- Glisse has no Textarea, Tooltip, Popover, Accordion, Table or date picker. Existing controllers remain; actual Glass supplies floating surfaces where appropriate.
- Closable/unsaved/frozen-width/reordered tabs, tokenized omnibox editing, terminal repeat keys, swipe rows and the held session switcher retain domain gestures. Ordinary SDK controls do not receive duplicate old press transforms.
- SessionPlaceSheet and MobileContentSheet remain persistent content/native-view positioning and pan owners; SDK modal sheets are used for task panels. Replacing these owners would change mounted content and native viewport lifetimes.
- The path-shaped switcher fan bond and morphing notice island use arbitrary clip paths. The SDK's rounded-rectangle optical shape does not represent that geometry. Their established gesture/shape rendering is an explicit exception; replacing only its backing would misrepresent its rim.
- Kept inactive owners must not open native questions or continue costly invisible lens drawing. Root attachment panels release the material after their exit animation; hidden measurement/kept surfaces use the documented refraction switch where geometry must remain mounted.

## Acceptance status

Source types, complete unit checks and the integrated source-only browser suites have passed for the integrated core. Actual App navigation/settings/list and session checks are kept in private evidence directories. Browser checks distinguish Chromium, automated WebKit and native device evidence.

Native iPhone Safari iOS27: the text backing rectangles initially appeared gone but the user later reported their return. Both rectangles and an optical lattice remain unresolved. Refraction-off clears the lattice; DITHER-off with refraction retained does not. These remain blockers for calling cross-platform visual acceptance complete.

Final consumer audit adds SDK revision/QR surfaces, key-row add, direct quota-unit SegmentedControl, public CodeButton tint, file preview error/save notices and plain wrapper cleanup. Hidden retained content uses existing show/visible/active booleans to suspend inherited refraction; it preserves DOM, editors and scroll state and does not force refraction on when shown again. The coverage and retained-owner browser checks are included in `glisse-ui`.

Covered App navigation now pauses optics until the back gesture reveals it, including settling and entrance ownership; direct actual-App counts are zero for connected inert copies. This removes proven hidden work. Visible-list WebKit scrolling still needs performance work and native validation; the material defects are open.
