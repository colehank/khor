#!/usr/bin/env bash
# Sourced only on the isolated hosted runner. No Gradle plugin or signing
# identity is required for the test-only APK.
set -euo pipefail
package_apk() (
    local target="$1" suite="$2"
    classes="$target/classes"
    sources=("$android/src"/dev/khor/rebuild/terminal/*.java "$android/$suite"/dev/khor/rebuild/terminal/*.java)
    if [[ "$suite" != test ]]; then
        sources+=("$android/common"/dev/khor/rebuild/terminal/*.java)
    fi
    if [[ "$suite" == test ]]; then
        bash "$android/ci/system_ime_labels.sh" "$target/system-ime-labels-tests"
    fi
    if [[ "$suite" == app ]]; then
        bash "$android/ci/clipboard.sh" "$target/ownership-tests"
        bash "$android/ci/input_flow.sh" "$target/input-flow-tests"
        bash "$android/ci/connection_choice.sh" "$target/connection-choice-tests"
        bash "$android/ci/network_change.sh" "$target/network-change-tests"
    fi
    manifest="$android/$suite/AndroidManifest.xml"
    mkdir -p "$classes"
    # Android SDK stubs omit LambdaMetafactory. javac emits Java 8 bytecode,
    # then D8 desugars lambdas and method references for minSdk 24.
    javac -encoding UTF-8 --release 8 -classpath "$platform" -d "$classes" \
        "${sources[@]}"
    "$tools/d8" --min-api "$min_api" --lib "$platform" --output "$target/apk" \
        "$classes"/dev/khor/rebuild/terminal/*.class
    "$tools/aapt2" link -o "$target/base.apk" -I "$platform" --manifest "$manifest" \
        --min-sdk-version "$min_api" --target-sdk-version 36 --version-code 1 --version-name 0.1
    (cd "$target/apk" && zip -q -0 "$target/base.apk" classes.dex lib/x86_64/libkhor_terminal.so)
    "$tools/zipalign" -P 16 -f 4 "$target/base.apk" "$target/aligned.apk"
    if [[ "$suite" == app ]]; then
        # Keep the normal entry point unsigned. The AVD uses the same code and
        # an otherwise identical, isolated test-only manifest and application ID.
        cp "$target/aligned.apk" "$target/unsigned.apk"
        python3 - "$manifest" "$target/smoke.xml" <<'PYTHON'
import sys
import xml.etree.ElementTree as ET
ns = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ns)
doc = ET.parse(sys.argv[1])
assert doc.getroot().attrib["package"] == "dev.khor.rebuild.mobile"
doc.getroot().set("package", "dev.khor.rebuild.mobile.smoke")
doc.find("application").set("{"+ns+"}testOnly", "true")
doc.write(sys.argv[2], encoding="utf-8")
PYTHON
        "$tools/aapt2" link -o "$target/smoke.apk" -I "$platform" --manifest "$target/smoke.xml" \
            --min-sdk-version "$min_api" --target-sdk-version 36 --version-code 1 --version-name 0.1
        (cd "$target/apk" && zip -q -0 "$target/smoke.apk" classes.dex lib/x86_64/libkhor_terminal.so)
        "$tools/zipalign" -P 16 -f 4 "$target/smoke.apk" "$target/aligned.apk"
    fi
    # Android installation requires a signature. This one-time, local test key
    # has no relationship with the project, user or release credentials.
    export KHOR_EPHEMERAL_PASSWORD
    KHOR_EPHEMERAL_PASSWORD=$(openssl rand -hex 16)
    keytool -genkeypair -alias test -dname CN=IsolatedTest -keyalg RSA -keysize 2048 -validity 1 \
        -storetype PKCS12 -keystore "$work/test.p12" -storepass:env KHOR_EPHEMERAL_PASSWORD
    apk="$target/probe.apk"
    "$tools/apksigner" sign --ks "$work/test.p12" --ks-pass env:KHOR_EPHEMERAL_PASSWORD \
        --out "$apk" "$target/aligned.apk"
    unset KHOR_EPHEMERAL_PASSWORD
    rm "$work/test.p12"
    "$tools/apksigner" verify "$apk"
    "$tools/zipalign" -c -P 16 4 "$apk"
    echo "Isolated APK verified. ZIP alignment 16384."
)
package_apk "$target" test
apk="$target/probe.apk"
