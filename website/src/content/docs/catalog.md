---
title: 19-Book Catalog
description: Canonical defect taxonomy and severity tiers in xpv.
---

Every `xpv` finding maps to a canonical rule ID in `catalog/present.yml`, citing a real book, page number, and severity tier:

1. **`wrong`**: factual or perceptual distortion (truncated bar zero baseline, misleading dual axis, unreadable contrast).
2. **`bad`**: comprehension friction (overloaded legends, clipped labels, poor table alignment).
3. **`ugly`**: typographic, spacing, or polish defects.

Inspect any rule or search the full embedded catalog from the CLI:

```sh
xpv book --format json
xpv book zero-baseline --format json
```
