# Open verification gaps
- Comprehensive CI runs 49412480279 and 49412491101 queued at checkpoint; inspect actual Linux/Windows jobs, regression counts, hermeticity and archive/install roundtrip evidence.
- Historical macOS diagnostic 49412013044 queued; macOS is no longer in acceptance scope by explicit owner direction, not a resolved or passed test. No further allocation investigation required.
- Real Windows workstation/vendor acceptance not established by this continuity checkpoint.
- Earlier conversation requirements and rejected designs not fully recovered; reconcile against accessible owner discussion and existing repo documentation.
No new application defect confirmed by this docs-only task. Recheck current evidence before acting.

Superseding checkpoint: all six workflows at 2c3ad98 passed. No confirmed regression at that SHA. Outstanding: new restricted Plan primitives require CI, actual session/HTTP dispatch and transition tests; path containment inherits documented concurrent mutation limitation; Windows native install/vendor validation and remaining roadmap acceptance.
