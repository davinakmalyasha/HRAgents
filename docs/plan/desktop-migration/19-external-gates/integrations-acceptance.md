# Integrations acceptance — provider contracts (Wave 1 core / Wave 2 wiring)

Per [`../20-external-gates-programme.md`](../20-external-gates-programme.md):
Wave 1 built the deterministic core (payloads, verification, idempotency,
consent gates) with test doubles; Wave 2 wired sealed Settings config,
dispatch drains, portal endpoints, desktop commands, and UI (all landed —
see `../13-implementation-status.md` §6aa). Provider credentials are sealed
at runtime via `keyfile::seal_file` next to the Resend key: Twilio auth
token → `twilio_auth_token.key`, Meta access token → `meta_access_token.key`,
psych provider HMAC secret → `psych_provider.key`, all in the app data
directory and cached in service memory; non-secret settings live in the
`messaging.config` / `psych_provider.config` settings keys. Tokens/secrets
never appear in settings JSON, views, or audit payloads.
`HRAGENTS_MESSAGING_BASE_URL` and `HRAGENTS_RESEND_BASE_URL` are loopback
test overrides only (debug builds honor any URL; release builds only
loopback HTTP). Secret **field names** below are the contract; values never
enter the repo. Status notes updated after Wave 2 integration (2026-12-16).

## WhatsApp/SMS gateway

Landed: `rust/crates/hragents-core/src/messaging.rs` (E.164 normalisation
incl. `08…` → `+62…`, Twilio + Meta payload builders, Twilio HMAC-SHA1
webhook verification, status mapping, opt-out/consent gates) +
`messaging_services.rs` (settings `messaging.config`, sealed tokens, outbox
`messaging_outbox` + `messaging_opt_outs`, explicit candidate send,
background drain, retry cap, Twilio/Meta webhooks) + Settings card (config,
send-queued-now, outbox with retry) + "Send via WhatsApp" on candidate
messages + portal webhook routes. Tests: `tests/e2e_messaging.rs` (5),
`tests/e2e_webhooks.rs` (3).

| Item | Contract |
|---|---|
| Prerequisites | Provider account (Twilio and/or Meta WhatsApp Cloud); a sender number / Meta phone-number identity; template approval where the provider requires it |
| Secret names (never values) | Twilio: account SID (non-secret identifier) + auth token (secret → sealed `twilio_auth_token.key`, memory key `twilio_auth_token`). Meta: phone number ID (identifier) + access token (secret → sealed `meta_access_token.key`). Twilio status callbacks are verified with the auth token over the configured `twilio_status_callback_url` (or the request Host + path). Meta status webhook (`/api/webhooks/meta`) validates the payload shape; app-secret signature validation is a provider-onboarding item if Meta requires it |
| Test-double evidence | Core unit tests with fake secrets (`test_auth_token_123` style fixtures in `messaging.rs` tests); replay recorded provider payloads/status webhooks through the builders + verifier before any live send. No live provider call in tests |
| Consent & human gate | Only messages a named human queued are sent; opt-out/consent re-checked at dispatch (Wave 2 outbox design, programme §Wave 2.1); candidate consent-withdrawn never receives messages; no auto-rejection content |
| Go-live checklist | ☐ Account + sender verified ☐ Templates approved ☐ Credentials sealed in Settings (screenshot shows names present, values masked) ☐ Test-double replay green ☐ One supervised live test message to an internal number ☐ Named HR sign-off: ______ |

## Psych-test provider import

Landed: `import_psych_provider_result` + `PsychProviderResultInput` in
`rust/crates/hragents-ipc/src/hiring_services.rs` and
`psych_services.rs` (provider config settings `psych_provider.config` with
HR provider id + `min_aptitude_bp` + `required_scale_minimums`, sealed
secret `psych_provider.key`, signed webhook
`POST /api/webhooks/psych-provider` with `X-Psych-Signature`; the handler
overwrites cutoffs/provider id from HR config and ignores any body-sent
cutoffs) — HMAC-SHA256 over the canonical `psych-provider-result/v1`
payload (`provider_id`, `provider_result_id`, `application_id`,
`aptitude_bp`, `provider_band`, sorted `scales`), `deny_unknown_fields`, and
provider-sent verdict fields (`passed`/`passed_standard`/`pass_fail`/
`result_passed`) **reject** the payload; `passed_standard` is derived in
code from the HR cutoffs, never deserialized from the provider body.
Manual psikotes recording with HR override
(`record_assessment`/`override_assessment`; originals never rewritten)
remains the fallback path. Settings card: Psych-test provider.
Tests: `tests/e2e_psych_provider.rs` (13), `tests/e2e_webhooks.rs` (3).

| Item | Contract |
|---|---|
| Prerequisites | Contract with a **certified** psych-test provider; data-processing terms signed; provider can emit HMAC-signed result payloads |
| Secret names (never values) | Provider HMAC signing secret → sealed `psych_provider.key` (entered in Settings; view reports `secret_configured` only); provider/result identifiers are non-secret (`provider_id`, `provider_result_id` in the signed canonical payload) |
| Test-double evidence | Signed fixture replay against `import_psych_provider_result`: replayed `(provider_id, provider_result_id)` → idempotent; tampered signature/payload → rejected; provider-supplied pass/fail fields → **rejected by design** (`passed_standard` derived in code from HR-configured `min_aptitude_bp` / `required_scale_minimums`, trusted-caller only) |
| Consent & human gate | Candidate consent for assessment processing recorded before import/use; results land as Psikotes **evidence only** — decisions stay with existing final-review (`record_final_review`) and HR-override gates; no auto-rejection |
| Go-live checklist | ☐ Certified provider contract signed ☐ Signing secret sealed ☐ Signed-fixture replay + tamper test green ☐ HR cutoffs configured in-app ☐ Named HR sign-off: ______ |

## Job-board feeds

Landed: `rust/crates/hragents-core/src/hiring.rs` — `indeed_xml_feed`
(Indeed XML), `job_board_json_feed` (format `hragents-job-boards/1`),
`rss_feed`, Google-for-Jobs JSON-LD; jobs syndicated only when **Open and
unexpired** (expiry from `jobs.expires_on`, schema v31, set on the FPPK
form); `export_job_board_feed` service + Tauri command (HR seat) + Hire
modal showing the generated payload with copy; `tests/e2e_job_boards.rs`
(3) + 12 core tests. Test harness: `tools/career-web/` (zero-dep local
Node, exports `hragents-web-applications/1` for desktop import).

| Item | Contract |
|---|---|
| Prerequisites | Publisher account on each chosen board (or a public feed URL the company controls); company name + apply-URL policy per board |
| Secret names (never values) | Board account credentials, if any, are per-board and sealed at Wave 2; the feed generators themselves take no secrets (public job text only — never candidate or payroll data) |
| Test-double evidence | Core tests in `hiring.rs` (feed shapes, empty-feed refusal, tag validation); preview a generated feed against a test Open job and diff against board spec before dispatch |
| Consent & human gate | Only Open, unexpired jobs are emitted — a closed/expired job must disappear from the next feed; apply URLs SSRF-safe (no internal/loopback targets); publishing remains a named HR act |
| Go-live checklist | ☐ Board accounts opened ☐ Preview feed accepted by board ☐ Expired-job disappearance verified ☐ Per-board named sign-off: ______ |

## Candidate async interviewer

Landed + wired: `rust/crates/hragents-ipc/src/candidate_interview.rs`
(std-only pure state machine, 22 standalone tests) +
`candidate_interview_services.rs` (persistence schema v31:
`candidate_interview_sessions` + `candidate_interview_answers`; HR create →
approve (reauth) → send returning the raw token once → list → mark-reviewed;
portal bearer endpoints `/api/candidate-interview` (GET) and
`/api/candidate-interview/{open,begin,answers,submit}`; expiring links
return HTTP 410) + HireWorkflow panel. By construction there is **no
score/verdict type**: `EvidenceSpan` carries no score fields, extraction is
evidence-only with a verbatim-quote check, and a named human rates/decides
(existing 1–5 human rating + deterministic aggregate in the AI-assisted
interview flow). `tests/e2e_candidate_interview.rs` (3).

| Item | Contract |
|---|---|
| Prerequisites | Legal-approved consent notice text (see below); HR-approved question set per job; candidate invitations issued only for consented applications |
| Secret names (never values) | No provider secrets in the core. The bearer token sent to the candidate is stored **hash-only** (`token_hash_hex`, SHA-256 computed outside the module; raw token never stored), single-use, expiring (`now <= expires_at` inclusive; HTTP 410 after) |
| Test-double evidence | Module unit tests compile standalone (`rustc --edition 2024 --test`) + service e2e (`tests/e2e_candidate_interview.rs`): send-without-approver rejected, expired submit rejected (HTTP 410 on the expired link), constant-time hash comparison, one-answer-per-question primary key, full session draft→sent→opened→in_progress→submitted→reviewed + erasure sweep |
| Consent & human gate | `send` requires a frozen `consent_notice_version` + recorded AI-processing consent (cf. `interview_ai_processing` in `interview_services.rs`); portal page must show the notice **before** answering, stating AI extracts/summarises evidence, produces no score/verdict, and a named human decides. `approved_by`/`reviewed_by` are named humans; candidate projection never includes `rubric_hint`, hashes, or approver/reviewer names |
| Go-live checklist | ☐ Legal reviews + approves notice text and version string ☐ HR approves question sets ☐ Fake-session replay green ☐ Portal endpoints re-verified on the office LAN URL ☐ Named legal sign-off: ______ Date: ______ |

## Cross-cutting rules (all four integrations)

- No secrets, `.env`, or real personal data in the repo; credentials sealed
  at runtime (Resend-key precedent). Report secret **names** only.
- Agents extract/communicate only; deterministic code decides state; a
  named human gates every consequential outcome. No auto-rejection, no
  model scoring, no pass/fail from providers.
- Test doubles/replay are the evidence until a provider contract exists;
  live provider tests stay out of the default gate.
