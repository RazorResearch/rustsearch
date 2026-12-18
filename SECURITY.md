# Security Policy

## Supported versions

rustsearch is in early development. Only the latest commit on `main` receives security fixes.

| Version | Supported |
|---|---|
| `main` (latest) | Yes |
| Older commits and releases | No |

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report vulnerabilities privately through GitHub:

1. Go to the [Security tab](https://github.com/RazorResearch/rustsearch/security) of the repository.
2. Click **Report a vulnerability**.
3. Describe the issue, how to reproduce it, and its possible impact.

You can expect:

- an acknowledgement within **7 days**;
- an assessment and, if confirmed, a plan for a fix;
- credit in the release notes, unless you prefer to stay anonymous.

Please give us a reasonable amount of time to release a fix before disclosing the issue publicly.

## Scope

Examples of issues we want to hear about:

- a web page able to send commands to the browser through the toolbar IPC channel;
- a way to run code or access local files from a web page beyond what the web engine allows;
- data about browsing (URLs, page content) leaking to Discord or any other third party;
- a way to make the updater install a file that is not the official release build;
- a way for a page to bypass the shields (load blocked content, or change shields settings);
- a way for a page to read the real values hidden by the fingerprinting protection, or to
  link the values it sees to those of another site.

Page rendering is handled by the system web engine (WebView2, WebKitGTK or WKWebView).
Vulnerabilities in those engines should be reported to their vendors.
