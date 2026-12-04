# Navigation and scrolling migration

Implemented on work/glisse-navigation from 5818c891a. Standard controls use the installed Glisse 1.0.2 public API.

| Surface | Component and owner |
| --- | --- |
| Primary navigation, narrow and wide | Real TabBar. SDK owns selection lens, press, drag and keyboard. App still owns routes and repeated-click collapse. Native Sequoia capability uses the existing system material path. |
| Desktop More | Real Menu with shared navigationItems. Capability-based native chrome keeps the controlled native trigger. |
| Mobile fifth More tab | Real TabBar seat plus retained controlled popup. SDK Menu has no controlled open/custom trigger API. The anchor is our own layout node, not queried from SDK internals. |
| Global search | Real SDK Button and SearchField; SDK owns icon, clear and field material. Native input refs, query/IME, Arrow/Enter/Escape, focus and rich async result rows remain with Khor. |
| Sidebar lists and browser/tab switchers | Real ScrollArea. Its forwarded ref is the true scroll div; existing pull refresh, TanStack virtual rows, scroll memory and band discovery use that same element. No second scrolling owner. |
| Page, content and history headers | Real Toolbar and ToolbarTitle. Public root grid layout lets fields shrink while actions retain their room. Portal seats and window drag/band refs stay mounted. |
| Closable/reorderable session tabs | Existing domain tab implementation with real Glass material. SDK TabBar cannot represent close actions, pinned/unsaved state, reorder bands or frozen close widths. Existing selection travel remains only here; Glass interactive is false. |
| Held session deck | Existing inverted-U picker and gesture state machine with real Glass material on the deck/editor. SDK has no held joystick/fan equivalent. Scroll handoff, cancellation and keyboard behavior are retained. Standard cancel/create/close actions are real Button controls. |
| ContentPill | Real Glass for compound business fields; explicit bare prop for children that already render an SDK field. Structural ContentDeck has no material or duplicate gesture engine. |
| Compound location field | Real Glass decoration behind the retained field container. bareLocation removes it for known search mode. The public decoration marker lets OfficePreview's find portal hide only our backing without remounting the field. |

## Retained integration limits

- App's persisted resizable sidebar and SideListSeat portal remain the width/collapse owner. SDK Sidebar introduces its own width/collapse wrapper with overflow:clip, while SDK Menu is nonportalled absolute content. Combining them would clip More, and public API supplies no safe portal escape. No private overflow override or second collapse state was introduced.
- PageField remains the token-aware browser address editor: selecting/removing a machine token at caret boundaries, IME, suggestions and in-pill composition are domain behavior. SDK Input has no bare in-pill mode; nesting it would add a second piece of glass. It now uses real Glass backing while retaining the native label/input controller. General fields use the shared input migration.
- Tab-strip close/open and sheet identity rows remain parts of their domain composite; standard standalone actions use SDK controls. The collapsed deck's small restore affordance retains its existing geometry and native button controller with real Glass backing.
- Narrow titles/search seats and the app shell keep their existing portal/layout ownership. Mobile webpage decks now use the shared ContentPill material while retaining the held session identity/address controller. Global search itself uses real SDK controls; rich async result rows keep their domain renderer with real Glass backing. Terminal and CodeMirror scrollers are not wrapped in ScrollArea.

## Verification

- Direct test:types passes. No generator, Cargo, npm test/build or native compilation was run on the source-only Mac.
- scripts/check-glisse-navigation.mjs exercises the production controls: reselect callbacks; keyboard selection; both More menus; 1,000-row virtual scrolling and filtering; one scrolling owner; reduced motion; capability-based native material; flexible location field and history back. Fixtures/reports live under Khor/caches/tmp.
- Existing check-session-navigation.mjs passes all point handoff, fan, threshold, lifecycle, cancellation, cyclic motion and geometry checks.
- The focused suite passes system Chrome and shared-cache WebKit2388 (PLAYWRIGHT_BROWSERS_PATH). The private full-App Vite candidate passes all16 combinations of Chromium/WebKit, desktop1440/narrow390, and0/1/3/60 machines, including reselect folding, settings navigation and true list scrolling. Direct search typing/clear/Chinese text/Escape also passes both engines and widths. The full-App test caught a closed-native-dialog shortcut regression; after the overlay-owner fix, actual Cmd+K, typing/clear/Chinese input and Escape pass Chromium and WebKit at both widths. Real-device Safari iOS 27 text backing/checkerboard regression remains a separate acceptance gate; Chrome or WebKit automation must not be described as proof of Safari repair.
- SDK TabBar mirrors label/icon content into aria-hidden optics. Tests and automation should address the accessible tab button by role/name, rather than count every copied data marker.

The focused suite also exercises native label-to-input focus through the compound address backing and restores the folded session deck by clicking through its real Glass backing. Public navigation dimensions use existing app tokens; check-px passes.
