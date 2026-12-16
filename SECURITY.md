# Security

## Report a problem

Report a vulnerability privately: on the repository's **Security** tab, choose **Report a
vulnerability**. Please do not open a public issue for it.

Say which version you use (shown in the main window's title bar), what you did and what happened.
A way to reproduce it helps most. I read reports as I can; this is a one-person project, so I
cannot promise a time, but a confirmed problem is fixed in the next release.

## What counts

CDM downloads files from addresses you give it, talks to your browser's extension, and updates
itself from this repository's releases. Problems in those paths are what matter most, for example:

- a web page or a download server making CDM write outside the download folder
- another program or web page controlling CDM through the browser extension's link
- an update that is not the release's own file

## Supported versions

Only the latest release gets fixes.

## Checking a download

Every release file is attested as built by this repository's workflow:

```
gh attestation verify <file> --repo kaan0d/custom-download-manager
```

The setup is also checked against the release's `SHA256SUMS.txt` before the app runs it.
