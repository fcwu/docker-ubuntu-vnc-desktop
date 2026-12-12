## ADDED Requirements

### Requirement: Lean Chromium in the labwc flavor
In the `labwc` flavor, Chromium started on the desktop by any means SHALL run without a GPU process, with `--renderer-process-limit=1`, and without the Translate, MediaRouter, OptimizationHints and spare-renderer features. Other flavors SHALL start Chromium without these flags.

#### Scenario: No GPU process on labwc
- **WHEN** a `labwc` container opens three tabs on different sites in Chromium
- **THEN** `ps` shows no `--type=gpu-process`, and the pages render on the desktop

#### Scenario: Other flavors unchanged
- **WHEN** an `xfce4` container starts Chromium
- **THEN** Chromium runs a `--type=gpu-process` and its command line has no `--renderer-process-limit`
