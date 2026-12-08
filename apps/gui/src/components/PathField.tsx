// A directory box that completes as it is typed in (2026-09-27).
//
// With no caller context, start at the selected machine's actual home (2026-10-18).
// Explicit paths stay intact; erasing a field does not fight the user's input.
// Focus offers the typed parent's children, with a bounded scrolling list.
//
// **Completion, not validation.** A machine that is slow, unreachable or
// refuses the listing means no suggestions and nothing else: the box
// keeps taking anything, and whether the path is real is still the
// verb's question, answered in the verb's own sentence (`DirPicker`'s
// head says why a check here would be a third opinion).
//
// **One listing per parent, per opening.** The cache lives as long as
// this component, and every dialog that draws it unmounts it on close, so
// a directory made since the last opening is listed afresh while typing
// back and forth over one parent asks once.
import * as PopoverPrimitive from "@radix-ui/react-popover";
import {useOverlayPortalContainer} from "@/components/ui/overlay-portal";
import {MENU_TALLEST} from "@/components/ui/menu-viewport";
import { useEffect, useLayoutEffect, useId, useRef, useState, lazy, Suspense, type ComponentProps, type ReactNode } from "react";

import { fetchLs, type DirListing } from "@/api";
import { OmniMenu } from "@/components/OmniMenu";
import { Input } from "@/components/ui/input";
import {IconFiles} from "@/components/icons";
import {Spinner} from "glisse";
import { gui } from "@/gen/catalog";
import { useFieldDismiss } from "@/hooks/use-field-dismiss";
import { imeKey } from "@/lib/ime";
import {directoryPrefix,homeRelative,settledPath,splitPath} from "@/lib/path-input";
export {settledPath,splitPath} from "@/lib/path-input";

const PathLocationPicker=lazy(()=>import("@/components/PathLocationPicker"));

/** How long typing has to pause before a machine is asked. */
const SETTLE_MS = 150;

type Offer = {
  /** Only the exact input this listing was filtered for can offer its rows. */
  typed: string;
  /** The typed parent these names complete, exactly as typed. */
  parent: string;
  /** The same parent as the machine spells it — for `~`, the real home. */
  real: string;
  names: string[];
  /** Which of `names` are directories (a file completes without `/`). */
  dirs: Set<string>;
  truncated: boolean;
};

export function PathField({
  machine,
  value,
  onValueChange,
  onSubmit,
  keepHome = true,
  files = false,
  placement = "below",
  menuLayout = "adaptive",
  inPill = false,
  icon,
  onKeyDown,
  ...rest
}: Omit<ComponentProps<"input">, "value" | "onChange" | "onKeyDown"> & {
  /** Where the directory is; `""` is this machine, the API's spelling. */
  machine: string;
  value: string;
  onValueChange: (value: string) => void;
  /** Enter with no suggestion lit — the form's own Enter. */
  onSubmit?: () => void;
  /** Whether an accepted completion keeps a typed `~`. The wizard's
      verbs expand `~` on the machine that runs them; `ws_add` takes
      absolute paths only, so its box swaps in the home the listing
      answered with rather than handing it a `~` to refuse. */
  keepHome?: boolean;
  /** Offer files too, not only directories — the conversation's 「a file
      on this machine」 (round CHAT). A file completes without a `/`. */
  files?: boolean;
  /** Bottom-deck completion opens above the field, inside the sheet. */
  placement?: "above" | "below";
  /** Toolbars keep suggestions floating; forms may grow inline on narrow screens. */
  menuLayout?: "adaptive" | "overlay";
  /** The surrounding navigation capsule already supplies the material. */
  inPill?: boolean;
  icon?: ReactNode;
  onKeyDown?: ComponentProps<"input">["onKeyDown"];
}) {
  const seat = useRef<HTMLDivElement>(null), menu = useRef<HTMLDivElement>(null);
  const portal=useOverlayPortalContainer(),floating=menuLayout==="overlay";
  const [menuRoom, setMenuRoom] = useState<{key: string; height: number}>();
  const menuKey = machine + "\0" + value;
  const cache = useRef(new Map<string, Promise<DirListing | null>>());
  const [offer, setOffer] = useState<Offer | null>(null);
  const [at, setAt] = useState(-1);
  const [shut, setShut] = useState(false);
  const [focused, setFocused] = useState(false);
  const [picking,setPicking]=useState(false);
  useFieldDismiss(focused, () => [seat.current,menu.current], () => {
    seat.current?.querySelector('input')?.blur();
    setFocused(false);
  });
  // Inline suggestions change the form's height. If a pointer blurs the
  // field on its way to an action, keep the list in place through that
  // click; otherwise the action moves between pointerdown and click and
  // the first press merely collapses the list.
  const pointer = useRef(false), blurPending = useRef(false);
  useEffect(() => {
    if (!focused) return;
    const down = () => { pointer.current = true; };
    const finish = () => {
      pointer.current = false;
      if (blurPending.current) { blurPending.current = false; setFocused(false); }
    };
    let pending: ReturnType<typeof setTimeout> | undefined;
    const clicked = () => { clearTimeout(pending); pending = setTimeout(finish, 0); };
    document.addEventListener('pointerdown', down, true);
    document.addEventListener('click', clicked, true);
    document.addEventListener('pointercancel', finish, true);
    return () => {
      clearTimeout(pending);
      document.removeEventListener('pointerdown', down, true);
      document.removeEventListener('click', clicked, true);
      document.removeEventListener('pointercancel', finish, true);
      pointer.current = false;
      blurPending.current = false;
    };
  }, [focused]);
  const [home,setHome]=useState<{machine:string;path:string}|null>(null);
  const edits=useRef({machine,typed:false});
  if(edits.current.machine!==machine)edits.current={machine,typed:false};
  useEffect(()=>{
    let live=true;
    fetchLs(machine,"").then(got=>{if(live)setHome({machine,path:directoryPrefix(got.path)})},()=>{if(live&&keepHome)setHome({machine,path:"~/"})});
    return()=>{live=false};
  },[machine,keepHome]);
  useEffect(()=>{
    if(value===""&&!edits.current.typed&&home?.machine===machine)onValueChange(home.path);
  },[value,machine,home,onValueChange]);
  const list = useId();

  // A different machine is a different disk: nothing listed for the
  // last one says anything about this one.
  useEffect(() => {
    cache.current.clear();
  }, [machine]);

  useEffect(() => {
    setAt(-1);
    setShut(false);
    const cut = splitPath(value);
    if (cut === null) {
      setOffer(null);
      return;
    }
    let live = true;
    const ls = (path: string) => {
      const key = `${machine}\0${path}`;
      let got = cache.current.get(key);
      if (!got) {
        // Silent on failure, by the ruling above: no suggestions is the
        // whole of what a machine that cannot answer costs.
        got = fetchLs(machine, path).catch(() => null);
        cache.current.set(key, got);
      }
      return got;
    };
    const timer = setTimeout(async () => {
      const { parent, leaf } = cut;
      let real: string;
      if (/^~[\\/]/.test(parent)) {
        // `""` is how `ls` asks for that machine's home; its answer
        // carries the real path, the only way to learn what that home
        // is called.
        const home = await ls("");
        if (!home) return live && setOffer(null);
        const under = settledPath(parent.slice(2));
        real = under === "" ? home.path : homeRelative(home.path,under);
      } else {
        real = settledPath(parent);
      }
      const got = await ls(/^~[\\/]$/.test(parent) ? "" : real);
      if (!live) return;
      if (!got) return setOffer(null);
      const low = leaf.toLowerCase();
      const names = got.entries
        .filter(
          (e) =>
            (e.dir || files) &&
            e.name !== leaf &&
            e.name.toLowerCase().startsWith(low) &&
            // Dot-named directories only when a dot was typed — a
            // shell's rule, and the one that keeps a home's forty
            // `.cache`s out of the first screen.
            (leaf.startsWith(".") || !e.name.startsWith(".")),
        )
        .map((e) => e.name);
      setOffer({ typed:value, parent, real: got.path, names, truncated:got.truncated, dirs: new Set(got.entries.filter((e) => e.dir).map((e) => e.name)) });
    }, SETTLE_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [value, machine, files]);

  const fresh = offer?.typed === value ? offer : null;
  const names = fresh?.names ?? [];
  const open = focused && !shut && (names.length > 0 || fresh?.truncated === true);

  useLayoutEffect(() => {
    const root = seat.current;
    if (!open || !root || floating) { setMenuRoom(undefined); return; }
    const dialog = root.closest<HTMLElement>('[data-slot="dialog-content"]');
    const body = root.closest<HTMLElement>('[data-slot="dialog-body"]') ?? dialog;
    const panel=root.closest<HTMLElement>('[data-content-panel]');
    if (placement === "above" && panel) {
      const sync=()=>{const viewport=window.visualViewport;const top=Math.max(panel.getBoundingClientRect().top,viewport?.offsetTop??0);setMenuRoom({key:menuKey,height:Math.max(0,root.getBoundingClientRect().top-top)});};
      sync();const resize=new ResizeObserver(sync);resize.observe(panel);window.visualViewport?.addEventListener("resize",sync);return()=>{resize.disconnect();window.visualViewport?.removeEventListener("resize",sync);};
    }
    if (!body || !dialog) return;
    // A menu inside a scrolling form must fit *its visible body*, not
    // merely the screen. Otherwise the body's clip cuts off the menu's
    // bottom border and last rows, whose gestures belong to that menu.
    const sync = () => {
      const menu = root.querySelector('[data-path-suggestions] > [data-menu-frame]');
      if (!menu) return;
      const footer = body === dialog ? dialog.querySelector('[data-slot="dialog-footer"]') : null;
      const css = getComputedStyle(body);
      const foot = parseFloat(css.paddingBottom) || 0;
      const reserve = footer ? footer.getBoundingClientRect().height + (parseFloat(css.rowGap) || 0) : 0;
      // A fitted task may grow when this menu appears. Measure that budget
      // from the shared container, so a menu isn't capped to zero by the
      // small, pre-completion frame and prevented from ever making it grow.
      const fitted = dialog.dataset.overlayPresentation === 'sheet' && dialog.dataset.overlayInitial === 'fit' && dialog.dataset.detent === 'half';
      const capacity = parseFloat(getComputedStyle(dialog).getPropertyValue('--task-sheet-room')) || 0;
      const growth = fitted ? Math.max(0, capacity - dialog.getBoundingClientRect().height) : 0;
      const room = Math.max(0, Math.floor(body.getBoundingClientRect().bottom - foot - reserve - menu.getBoundingClientRect().top + growth));
      setMenuRoom(was => was?.key === menuKey && was.height === room ? was : {key: menuKey, height: room});
    };
    sync();
    const resize = new ResizeObserver(sync);
    resize.observe(body);
    window.addEventListener('resize', sync);
    window.visualViewport?.addEventListener('resize', sync);
    return () => {
      resize.disconnect();
      window.removeEventListener('resize', sync);
      window.visualViewport?.removeEventListener('resize', sync);
    };
  }, [open, menuKey, placement, menuLayout]);

  const take = (name: string) => {
    if (!fresh) return;
    const base =
      !keepHome && /^~[\\/]/.test(fresh.parent)
        ? directoryPrefix(fresh.real)
        : fresh.parent;
    onValueChange(fresh.dirs.has(name) ? directoryPrefix(`${base}${name}`) : `${base}${name}`);
  };

  const Field = inPill ? 'input' : Input;
  const browser=picking?<Suspense fallback={null}><PathLocationPicker key={machine} machine={machine} path={settledPath(value)} onCancel={()=>setPicking(false)} onPick={path=>{onValueChange(path);setPicking(false);}}/></Suspense>:null;
  const browseButton=!files?<button type="button" data-path-browse aria-label={gui.dir_picker} title={gui.dir_picker} disabled={rest.disabled||picking}
    onClick={()=>{setShut(true);setFocused(false);setPicking(true);}} className="grid size-(--glass-item-h) flex-none place-items-center rounded-full text-muted-foreground hover:bg-fill disabled:opacity-40 focus-visible:outline-2 focus-visible:outline-ring">
    {picking?<Spinner size="sm"/>:<IconFiles/>}
  </button>:undefined;
  const anchor=(
    <div ref={seat} className="relative min-w-0 flex-1">
      <Field
        {...rest}
        {...(!inPill?{icon,trailing:browseButton}:undefined)}
        role="combobox"
        aria-expanded={open}
        aria-controls={list}
        aria-autocomplete="list"
        autoComplete="off"
        spellCheck={false}
        placeholder={gui.dir_path_hint}
        value={value}
        onChange={(e) => {edits.current.typed=true;onValueChange(e.target.value)}}
        onFocus={(e) => { blurPending.current = false; setFocused(true); rest.onFocus?.(e); }}
        onBlur={() => { if (pointer.current) blurPending.current = true; else setFocused(false); }}
        onKeyDown={(e) => {
          if (imeKey(e)) return;
          onKeyDown?.(e);if(e.defaultPrevented)return;
          if (open && names.length > 0 && e.key === "ArrowDown") {
            e.preventDefault();
            setAt((n) => (n + 1) % names.length);
          } else if (open && names.length > 0 && e.key === "ArrowUp") {
            e.preventDefault();
            setAt((n) => (n <= 0 ? names.length - 1 : n - 1));
          } else if (open && names.length > 0 && e.key === "Tab" && !e.shiftKey) {
            e.preventDefault();
            take(names[at < 0 ? 0 : at]);
          } else if (e.key === "Enter") {
            if (open && at >= 0) {
              e.preventDefault();
              take(names[at]);
            } else {
              onSubmit?.();
            }
          } else if (open && e.key === "Escape") {
            // The dialog's own Escape stands down while this is open
            // (`ui/dialog`, `aria-expanded`), so the first Escape
            // closes the list and the second the dialog.
            setShut(true);
          }
        }}
      />
      {/* Adaptive forms retain their in-flow narrow layout. Explicit floating
          completions share the portaled menu owner with other rich fields. */}
      {open && !floating && (
        <div id={list} role="listbox" data-path-suggestions>
          <OmniMenu menuRef={menu} key={machine+"\0"+value}
            style={menuRoom?.key === menuKey ? {maxHeight: menuRoom.height} : undefined}
            rows={{
              groups: [
                ...(fresh?.truncated ? [{key:"cut",label:gui.path_results_cut,role:"text" as const,candidates:[]}] : []),
                {
                  key: "dirs",
                  label: "",
                  role: "text",
                  candidates: names.map((n) => ({ key: n, label: n })),
                },
              ],
              at,
            }}
            onPick={take}
            className={placement === "above" ? "absolute bottom-full z-20 mb-in w-full rounded-lg shadow-(--shadow-float)" : `absolute top-full z-20 mt-1 w-full rounded-lg shadow-(--shadow-float)${menuLayout === "adaptive" ? " [[data-narrow]_&]:static" : ""}`}
          />
        </div>
      )}
    </div>
  );
  if(!floating)return <>{anchor}{browser}</>;
  return <><PopoverPrimitive.Root open={open} onOpenChange={on=>{if(!on)setShut(true);}}>
    <PopoverPrimitive.Anchor asChild>{anchor}</PopoverPrimitive.Anchor>
    {open&&<PopoverPrimitive.Portal container={portal}><PopoverPrimitive.Content id={list} role="listbox" data-path-suggestions
      align="start" side={placement==='above'?'top':'bottom'} sideOffset={4} collisionPadding={8}
      collisionBoundary={seat.current?.closest<HTMLElement>('[data-session-content-pane]')??undefined}
      onOpenAutoFocus={event=>event.preventDefault()} onCloseAutoFocus={event=>event.preventDefault()} onFocusOutside={event=>event.preventDefault()}
      onPointerDownOutside={event=>{if(seat.current?.contains(event.target as Node))event.preventDefault();}}
      className="z-50 outline-none" style={{width:'max-content',minWidth:'var(--radix-popover-trigger-width)',maxWidth:'var(--radix-popover-content-available-width)',maxHeight:`min(${MENU_TALLEST}px, var(--radix-popover-content-available-height))`}}>
      <OmniMenu menuRef={menu} key={menuKey} style={{maxHeight:'inherit'}} rows={{groups:[
        ...(fresh?.truncated?[{key:'cut',label:gui.path_results_cut,role:'text' as const,candidates:[]}]:[]),
        {key:'dirs',label:'',role:'text',candidates:names.map(name=>({key:name,label:name}))},
      ],at}} onPick={take} className="max-h-[inherit] shadow-(--shadow-float)"/>
    </PopoverPrimitive.Content></PopoverPrimitive.Portal>}
  </PopoverPrimitive.Root>{browser}</>;
}
