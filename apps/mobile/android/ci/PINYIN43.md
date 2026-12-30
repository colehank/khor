# Incremental system-Chinese candidate acceptance, isolated API36 AVD

Base is `435391139`, whose real Gboard Latin gate passed in job 52725664305.
That result expressly leaves `candidate_selection` and `pinyin` manual. The
Latin Activity expects `ab `, and its observer permits only editor/a/b/space;
it cannot become a Chinese-candidate test by changing an expected string.

## First slice: fixed public language metadata, no UI or input

`SystemPinyinInventory` is a separate test-only instrumentation class in the
existing disposable probe APK. It uses public InputMethodManager/InputMethodInfo
language metadata for the selected IME. It does not use UiAutomation, open a
keyboard/settings page, read keyboard history/preferences, dump system state,
query dictionaries, change language/network, or send any input. No production
manifest, permission, default renderer or original test is changed.

The Python entry accepts only the existing hosted-policy, fresh `KhorIsolated`
API36/16KiB AVD under RUNNER_TEMP with one explicit emulator serial. It refuses a
pre-existing probe package and reuses the exact original owned install/cleanup.
It confirms the selected keyboard's system partition and native system flag.
No IME/package is installed except the existing owned probe APK; no new SDK,
external IME, language pack, server or downloader is used by this slice.

Only fixed engine labels and booleans are exported: selected-system identity
known, inventory complete, Chinese keyboard subtype declared/enabled, current
subtype known/Chinese. No actual package/component ID, locale tag, description,
subtype extras, candidate text, settings/dumpsys contents or input history is
emitted or saved. Arbitrary fields/verdicts or non-booleans are rejected.

A Chinese declaration is not proof of Pinyin layout, offline dictionary or a
shown candidate. Output therefore always has `candidate_observed=false`,
`candidate_visible=false`, `offline_lexicon_verified=false`,
`system_candidate_verified=false`, `exact_commit_verified=false`. The second
false must be interpreted with the first: **not observed**, not proof of an
absent candidate bar. A complete enabled Chinese environment is `manual` with
`candidate_ui_not_observed`; missing declarations/enabling are `missing` with a
fixed reason. Incomplete inventory is explicitly distinguished from a proven
missing language. Instrumentation/ownership failure exits nonzero and reports
`manual/inventory_unavailable`, with no captured stdout/stderr or exception text.
No status in this first slice counts as a system-Chinese acceptance pass.

The unchanged rebuild-android workflow continues to invoke only the original
`emulator.sh` entry. When its existing `KHOR_SYSTEM_IME_QA=1` is selected, the
entry now sources the metadata-only helper **after all original** English IME,
probe, remote, workbench, reference and creator gates have completed. The helper
refuses standalone use or an absent opt-in. It neither sources/repeats the
emulator owner nor changes workflow triggers, step/job bounds or guard policy.
Its extra metadata command has a 2-minute ceiling within the existing job
budget. The same owner's original EXIT trap still cleans its one fresh AVD.

Before instrumentation executes, `pm list instrumentation` must confirm the
installed probe APK exposes exactly one expected class/target. A missing,
duplicate or wrong-target declaration fails explicitly; source presence alone
is not package evidence. The original APK build's test-source glob includes
the new test-only class. No existing test/default instrumentation is replaced.
The coordinator dispatches the unchanged CI entry with this reviewed increment;
never run it on a workstation, self-hosted fleet or physical device.

Source-only commands (no SDK/device/product process):

```sh
python3 -BS apps/mobile/android/ci/pinyin_inventory_test.py
python3 -BS apps/mobile/android/ci/system_ime_test.py
bash -n apps/mobile/android/ci/pinyin_inventory.sh
```

Java typechecking/APK and actual AVD metadata still require CI; they were not
executed on the source-only host. Preserve failed compilation/inventory records.

## Existing repeatable substitute, honestly classified

The unchanged original ProbeActivity uses the real Android TerminalView and
InputConnection APIs for `zhong` then `中文` preedit, no premature sink write,
one exact UTF-8 Chinese commit, stale/pending composition retirement, actual
HOME/stop, same-instance read-only resume and revoke/blank viewport. It runs in
the original emulator entry. This is **synthetic native composition plus real
Android lifecycle/rendering**, not system Pinyin or actual candidate selection.

The separately preserved `system_ime.py` uses the actual preinstalled system
Gboard, actual accessible key locations and real taps, exact Latin bytes,
served-connection/foreground ownership and same-instance read-only return.
This is **real system Latin IME**, not Chinese composition/candidates. Neither
substitute closes Chinese system-candidate or physical-phone coverage. No
`adb input text`, clipboard paste, injected commitText, guessed candidate,
synthetic keyboard or failed-key retry may be relabeled as that coverage.

## Next slice, contingent on the actual fixed inventory

Only after the selected built-in environment is known will the isolated UI
path be selected. A fresh empty AVD may use its existing system language UI to
choose a built-in **offline** Pinyin layout. No download/install button,
external network dependency, APK/IME substitution or personal keyboard is
allowed. If availability cannot be confirmed, retain explicit missing/manual
instead of blindly touching a settings page or relaxing the English observer.

A genuine candidate gate must separately prove all of these before emitting a
positive result: same foreground Activity/window/editor and served connection;
actual system-key taps for the fixed synthetic Pinyin sequence; local preedit
with zero committed bytes; an actual accessible candidate with the exact fixed
synthetic target, correct IME window and two fresh stable observations; exactly
one candidate tap and exact UTF-8 sink effect. Candidate absence/ambiguity,
unobservable ownership or changed connection must refuse the tap. Actual
background/return and revocation while preedit/candidate exists need their own
negative scenarios, preserving unchanged input/freshness/ownership deadlines.
Old callbacks/candidates cannot restore an old authority. These are future real
controls, not assertions manufactured from subtype metadata or a PASS fixture.
