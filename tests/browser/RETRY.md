# Borrowed Browser explicit retry

The application keeps the original selected exit and authorization scope. Retry
retires its old lease even when the last CONNECT status is `Connected`. One
existing five-second budget covers reacquiring the lease and receiving the new
main-document response. CONNECT alone does not complete this check. A response
with a slow body releases this connection watchdog; it does not claim the page
has finished loading. Nothing automatically retries a navigation or submits a body.

The native reconnect uses a fresh nonpersistent data store/proxy pool. This also
starts fresh ephemeral cookies/cache; it retains the displayed old document until
the new document commits. Old views and navigation tickets cannot update it.
The original authority and scope remain mandatory, including after regrant.

On an unlocked macOS QA machine, use an exclusive private directory for each run:

```sh
cargo test --offline --locked -p khor-desktop --features browser --lib browser_client::
mkdir -m700 "$QA_ROOT/native" "$QA_ROOT/run"
python3 tests/browser/build_probe.py --entry retry --root "$QA_ROOT/native"
python3 tests/browser/retry_view.py --binary "$QA_ROOT/native/ProxyProbe.app/Contents/MacOS/probe" --root "$QA_ROOT/run"
```

`QA_ROOT` must be an existing directory owned by the current user, mode 0700.
The native test opens only its owned window. A self-hosted HTTP target reports
that the second GET arrived before the driver retries through a second private
proxy. It asserts the old view remains attached until commit, the new response
is rendered, authority substitution fails, ordinary refresh preserves the native store and server cookie, exactly four GETs occur, no POST
occurs, and close detaches the views. It does not exercise remote Host revocation;
the private IPC matrix separately checks original-scope rejection, stale events,
no automatic reconnect, first-response timeout, and slow-body behavior.

The existing four-window lifecycle acceptance is explicitly opt-in:

```sh
cargo test --offline --locked -p khor-desktop --features browser --lib browser_client::tests::native_windows::four_real_windows_are_bounded_and_drop_reclaims_helpers_and_profiles -- --exact --ignored
```
