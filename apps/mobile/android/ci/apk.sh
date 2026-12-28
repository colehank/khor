#!/usr/bin/env bash
# Sourced only on the isolated hosted runner. No Gradle plugin or signing
# identity is required for the test-only APK.
set -euo pipefail
package_apk() (
    local target="$1" suite="$2"
    classes="$target/classes"
    mkdir -p "$classes"
    # Android SDK stubs omit LambdaMetafactory. javac emits Java 8 bytecode,
    # then D8 desugars lambdas and method references for minSdk 24.
    javac -encoding UTF-8 --release 8 -classpath "$platform" -d "$classes" \
        "$android/src"/dev/khor/rebuild/terminal/*.java "$android/$suite"/dev/khor/rebuild/terminal/*.java
    "$tools/d8" --min-api "$min_api" --lib "$platform" --output "$target/apk" \
        "$classes"/dev/khor/rebuild/terminal/*.class
    "$tools/aapt2" link -o "$target/base.apk" -I "$platform" --manifest "$android/$suite/AndroidManifest.xml" \
        --min-sdk-version "$min_api" --target-sdk-version 36 --version-code 1 --version-name 0.1
    (cd "$target/apk" && zip -q -0 "$target/base.apk" classes.dex lib/x86_64/libkhor_terminal.so)
    "$tools/zipalign" -P 16 -f 4 "$target/base.apk" "$target/aligned.apk"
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
