# Android RC packages

Every new numbered RC includes khor-android-arm64-app in candidate schema 3.
An APK must be signed, non-debuggable, package io.github.colehank.khor,
ARM64, minSdk 24 and verified for 16 KB alignment. Its embedded frontend and
source commit must match the frontend used by all other platforms.
Previous schema 1 and 2 releases remain readable. Unsigned branch preflights
continue to use schema 2.

The android-signing environment stores the PKCS#12 keystore and passwords.
The public signing certificate is pinned in scripts/android_release.py and
the website verifier. The certificate fingerprint is also stored in the
repository variable KHOR_ANDROID_CERT_SHA256 so the build independently
checks the signing result. Preserve this key across releases for in-place
APK upgrades. CI deletes its temporary keystore after the build.

Android versionCode is major * 100000000 + minor * 1000000 + patch * 10000
+ RC number * 2, with minor and patch below 100 and RC number below 5000.
This preserves ordering across RC, patch and minor releases. VersionName
keeps the numeric workspace version, consistent with other Khor apps.
Stable promotion reuses the verified RC APK, including its version code and
signature. Google Play distribution is separate from this pipeline.

The immutable v0.2.0-rc.47 release predates schema 3 and cannot accept assets.
Its same-source Android supplement uses tag android-v0.2.0-rc.47, points at
the original RC commit and reuses its frontend run. The website accepts that
supplement only when source, frontend run, certificate, APK metadata and
GitHub digests match. Later RCs serve the APK directly from their own release.

The website workflow pins the maintained website source commit, avoiding
the retired feat/site-story branch. Its download selector validates both
the ordinary release manifest and Android receipts before showing links.
