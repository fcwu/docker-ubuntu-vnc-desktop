## Why

The `labwc` flavor is the light desktop, about 100 MiB at idle, but Chromium on it takes about 400 MiB more. Measured on Ubuntu 26.04 arm64, 60 seconds after opening example.com, wikipedia.org and httpbin.org/html in three tabs: 475 MiB for the whole container without the flags below, 318 MiB with them. The GPU process is gone and renderers drop from 6 to 5.

## What Changes

- In the `labwc` flavor, Chromium starts with `--disable-gpu --in-process-gpu --renderer-process-limit=1 --disable-features=Translate,MediaRouter,OptimizationHints,SpareRendererForSitePerProcess --no-first-run`.
- Trade-off: no WebGL; pages draw in software. Site isolation stays on, so `--renderer-process-limit=1` only makes tabs of the same site share a renderer.
- Other flavors are unchanged.

## Capabilities

### New Capabilities

### Modified Capabilities
- `desktop-runtime`: Chromium flags in the `labwc` flavor.

## Impact

- New `/etc/chromium.d/vncd-lean`, read by the Chromium wrapper in every image and acting only when `VNCD_DESKTOP=labwc`.
- README: the `labwc` description mentions the trade-off.
