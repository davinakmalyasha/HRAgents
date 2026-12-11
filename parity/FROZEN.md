# Parity corpus freeze

Frozen for Gate 5 cutover reference. Regenerating fixtures must reproduce these hashes byte-for-byte; any divergence is a build failure, not a warning.

Python oracle commit: ee19c72

Hashes are of the LF-normalized files; the exporter writes `newline="\n"` so Windows and Linux produce identical bytes.

Intentional divergence (2026-12-10 production-readiness round 2): the six `payroll_*.json` fixtures were regenerated for the corrected PPh 21 values (legacy unkeyed TER tables now scale PTKP /12 instead of subtracting annual PTKP from one month; see the header in `rust/crates/hragents-core/tests/payroll_parity.rs`). Regenerating from the Python oracle would restore the bug. All other fixtures remain byte-identical to the oracle.

| Fixture | SHA-256 |
|---|---|
| audit_hashes.json | `422ac5bbfd71ff9ec93a850608fc17862053f29c9168913d1497efe5adfe1616` |
| money.json | `41348f364b2259726abc42a62cd714037264f4f4988ffc592968c2d435468081` |
| money_operations.json | `ac8556741ff872cc961a998c0850a54fbdbf7b2055424383a31e9f884899ba83` |
| payroll_1000.json | `f3323bfd6dba0322828ffd0bdb3938520b4425900ab53b488182de0d0042a7b8` |
| payroll_absence.json | `2db97a22bdc84a2580b09c97a242b5364acb1e84225f6698d0f7af30728dfad0` |
| payroll_bpjs.json | `81cd580b7ecf5ddcdfa68efd6a80d96fe40d78fa4fab46c1d196f971f14233f0` |
| payroll_final.json | `c1f3ff30bbc1da75a87a64c58eb32998d5dde9e07f4e58fdac56b05455c57cde` |
| payroll_monthly_full.json | `14e59f7485031eb79d8899a180806e1b0be6c026cf166942616a81d07b711655` |
| payroll_overtime.json | `dab39ce78f28c7a3abbbaf4d35881aad7652760b46c7440cbef37fd5c730802b` |
| payroll_pph21.json | `ac71e8d60995c0d3d57e6bd93aa5e4114aef8aa6424a8a29211b48956880d619` |
| payroll_thr.json | `c629ec5eeda0877a927a89681a8542b67b164c836317a5b5bf4e205a52dfa8ea` |
| payroll_thr_full.json | `15e56388204b7c10832e4438b69b24a131ffb00942e14cf14c338a5280cef410` |
| scoring_dimensions.json | `74c91fb9718a2cbac52d0269d7d417771f7cb811ff19a273d5be1ebb37df58c9` |
| scoring_aggregate.json | `ec99f798b6f1c2f8ebdfb1e2fc2549e82ce4f410e3a891bfbe3cef6645076b9a` |

Regenerate: `uv run python scripts/parity_export.py parity/fixtures`
