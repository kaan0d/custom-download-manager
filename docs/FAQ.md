# FAQ and troubleshooting

## Windows warns when I run the setup

SmartScreen warns about programs without a paid code-signing certificate. Choose **More info**, then
**Run anyway**. To check the file first, see "Checking a download" in [SECURITY.md](../SECURITY.md).

## The browser button says CDM is not found

- Install CDM with the setup, then start it once. The setup registers the browser link; a portable
  copy registers nothing, so the extension does not reach it.
- Add the extension from the [Chrome Web Store](https://chromewebstore.google.com/detail/hjgmhnockeogapagnokmmfeamghhjkgf).
  A copy loaded unpacked from the release's `-extension.zip` works too.
- Restart the browser after the first install.

## Where are my list and settings?

In `%APPDATA%\customdownloadmanager` (a portable copy: the `data` folder beside the program).
`downloads.json` is the list; the program keeps earlier copies beside it. If the list is damaged,
CDM says so at the start and opens the last good copy.

## Where is the log?

`logs\cdm.log` in that folder. It is the file to attach to a bug report; look it over first, since it
holds the addresses of your downloads.

## A download is slow, stops or fails

- Some servers refuse many connections to one file. Retry the download; CDM retries failing
  connections by itself and shows Retrying in the Status column.
- An antivirus or a firewall may be interfering; try with it off for CDM's folder.
- Look at the end of the log (above) for the error.

## Does it update itself?

It says when a newer release exists; nothing is installed until you press **Update**. Turn the check
off in Options → General.

## Report a bug or ask for a feature

Use the [issue forms](https://github.com/kaan0d/custom-download-manager/issues/new/choose). For a
security problem, see [SECURITY.md](../SECURITY.md). For questions, use
[Discussions](https://github.com/kaan0d/custom-download-manager/discussions).
