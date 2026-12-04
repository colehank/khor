# simple-liquid-glass

- Package: `simple-liquid-glass@6.0.0` (exact version in package-lock.json)
- Source: https://github.com/lucaperullo/simple-liquid-glass
- License: MIT; the package's LICENSE and THIRD_PARTY_NOTICES.md are included in built assets under `licenses/simple-liquid-glass/`.

Khor uses the published `backdrop` and `webgl` entries. There is no vendored renderer or shader fork. The package's analytical rounded-edge optics include its upstream liquidGL attribution. Khor owns the rounded perimeter mask and lifecycle adapter in `src/lib/liquid-glass.ts`; shared CSS tint, blur, controls, input and scroll behavior remain Khor's.

All enabled clients use the same WebGL engine and parameters. The automatic platform-dependent SVG selector and optional pointer/motion effects are not used. Capture is shared by the conversation controls, with mounted message sections and a 16 MiB snapshot budget; this budget does not include active GPU textures or decoded media. The browser compositor softens live backing text and bounds its luminance for readable foreground controls, with stronger protection during text entry; only the library perimeter layer supplies refraction and slight scatter. Browser regression evidence does not establish physical-device frame rate or keyboard behavior.
