import type { Metadata } from 'next'

export const metadata: Metadata = {
  title: 'HR automation for Indonesian SMEs, local and audit-grade',
  description:
    'Desktop HR automation for Indonesian SMEs: Jakarta business dates, UU PDP consent and retention workflows, human-sent candidate messages, and operator-verified BPJS/PPh 21/THR tables.',
  alternates: { canonical: '/hr-automation-indonesia/' },
}

const GITHUB = 'https://github.com/davinakmalyasha/HRAgents'
const DOCS = 'https://davinakmalyasha.github.io/HRAgents/latest/'

export default function Indonesia() {
  return (
    <>
      <section className="hero">
        <div className="container">
          <p className="eyebrow">Indonesia · local desktop</p>
          <h1>HR automation built for how Indonesian SMEs actually run.</h1>
          <p className="lede">
            One HR person, a candidate pipeline, a Jakarta calendar, and a
            data-protection law that expects consent and erasure to be real.
            HRAgents runs as a local desktop app on the HR laptop, with an
            offline extractor by default, and keeps the record.
          </p>
          <div className="actions">
            <a className="button primary" href={DOCS}>
              Documentation
            </a>
            <a className="button" href={GITHUB}>
              GitHub
            </a>
          </div>
        </div>
      </section>

      <section>
        <div className="container">
          <h2>Local by design</h2>
          <div className="grid">
            <article className="card">
              <h3>Business dates in WIB</h3>
              <p>
                Leave years, probation ends, contract expiry and retention clocks
                are read in <code>Asia/Jakarta</code>, configurable per
                deployment. A server in UTC no longer runs a day behind after
                midnight.
              </p>
            </article>
            <article className="card">
              <h3>Statutory tables, not guesses</h3>
              <p>
                BPJS, PPh 21, overtime and THR logic ship as empty shells. A
                named human enters the rates from the regulation and verifies
                them; payroll refuses to compute before that.
              </p>
            </article>
            <article className="card">
              <h3>UU PDP workflows</h3>
              <p>
                Consent is recorded with a purpose, withdrawals need a reason,
                erasure walks a ledger, and retention computes what is due for
                human review.
              </p>
            </article>
            <article className="card">
              <h3>Human-sent messages</h3>
              <p>
                The app prepares the exact text or calendar file; a named
                operator sends it through their own mail app, and
                <code>mark_sent</code> records the act. There is no SMTP
                auto-send and no messaging API.
              </p>
            </article>
          </div>
        </div>
      </section>

      <section>
        <div className="container">
          <h2>What leaves the host</h2>
          <p className="section-lede">
            By default: nothing. The offline keyword extractor, local document
            storage, and local SQLCipher database are the defaults. An operator
            who configures DeepSeek through OpenCode Go decides that the CV or
            policy text leaves the laptop; the key is read from the shell
            environment and never stored.
          </p>
          <table>
            <tbody>
              <tr>
                <td>Model</td>
                <td>Offline keyword extractor by default; DeepSeek V4.1 Flash through OpenCode Go when configured.</td>
              </tr>
              <tr>
                <td>Documents</td>
                <td>Encrypted local files beside the SQLCipher database.</td>
              </tr>
              <tr>
                <td>Email</td>
                <td>No auto-send. The app prepares mailto/ICS; the operator sends from their own mail app.</td>
              </tr>
              <tr>
                <td>Analytics</td>
                <td>None on this site and none in the product.</td>
              </tr>
            </tbody>
          </table>
        </div>
      </section>

      <section>
        <div className="container">
          <h2>Getting started</h2>
          <p className="section-lede">
            Five minutes, no admin rights, no cloud keys. The desktop build runs
            through the real Rust services; the browser preview uses demo data.
          </p>
          <div className="actions">
            <a className="button primary" href={`${DOCS}quickstart/`}>
              Quickstart
            </a>
            <a className="button" href={GITHUB}>
              Source
            </a>
          </div>
        </div>
      </section>
    </>
  )
}
