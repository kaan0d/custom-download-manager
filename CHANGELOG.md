# Changelog

Each release's notes on GitHub come from its section here (`## [X.Y.Z]`, see
`.github/workflows/release.yml`). The history before this fork is Mister Download Manager's, in
its own repository.

## [Unreleased]

## [0.10.3]

- When a finished download can't be opened, the log now records Windows' error.
- The setup window says Connected only while a browser really has the extension, not forever after it connected once. Without it, "Add from store" opens the Chrome Web Store.
- The notification area icon opens the window on a double click only. A single click does nothing: the download cards it showed, and their switch in Options, are gone.
- The time line under a corner card runs down smoothly: with the main window in the tray it jumped.
- The menus say what opens a window: File → Add link... and Options → All options... (was Advanced...).
- Help → Report a problem copies the version and the end of the log and opens the issue form. CDM sends nothing itself.
- The setup and the portable zip no longer carry the extension's folder. The extension comes from the Chrome Web Store; the unpacked copy stays a download on the release page.
- The extension's download on the release page is named `custom-download-manager-<version>-extension.zip`.

## [0.10.2]

- The Chrome Web Store extension is accepted by the app: its store ID is allowed in the browser setup, which the store's own copy needed (it has an ID of its own, not the unpacked one's). The app's "Show me how to add the extension" opens the store page.
- A damaged or unreadable download list is now said at the start: an earlier copy is opened, or CDM starts empty, and the card names the file where the damaged list is kept. Before, the list changed without a word.
## [0.10.1]

- A finished download's row has a folder button left of its three dots. Options → Downloads says what a double-click on it does: open the file (default), its folder or its details. Details is also in the three dots menu, and Open and Open folder in the right-click menu.
- A download whose connection keeps failing shows Retrying in its Status column.
- The log no longer fills with the FTP library's "transfer stream dropped" notice.
- Download video and the setup page no longer search the PATH on the window's thread: a sleeping or network folder there froze them.
- The video tools' setup page says what they weigh: about 30 MB (about 70 MB with Node.js), not 100 and 140.
- The delete questions (the window's, Options and the browser popup's) no longer say a file is erased for good or can't be undone: a finished file goes to the Recycle Bin, and the question says so.
- Update from the app or the notification works again: the setup asks CDM to quit, but CDM waited for the setup to finish, so the setup gave up after 30 s with "did not close in time" and nothing was updated.

## [0.10.0]

- Dialogs and menus are a step lighter than the main window and have a thin outline, so their edges are easy to see.
- Texts across the app and the extension are rewritten: shorter, plainer and saying what to do. Messages no longer point to menus or settings that don't exist.
- A video whose address the site refuses is looked up once more by itself. Refused again, CDM says when yt-dlp is out of date and offers a button that updates it and tries again.
- YouTube downloads no longer stop a few percent in with "link expired" where an old yt-dlp is on the computer: CDM downloads and uses its own yt-dlp and ffmpeg, keeps them up to date, and says where the other copy is.
- The automation API (off by default, its command line tool already gone) is removed.

## [0.9.0]

- A video lookup no longer fails with "file exists" after an earlier run was killed.
- A connection that finishes its part now helps the part that would finish last, and takes a share that matches its speed.
- Refresh download address works for videos: pick the video again in the browser and the waiting download goes on, instead of a second row.
- The browser's video menu has a Video only, no sound filter, on sites that serve the picture and the sound apart.
- Download video offers Subtitles only, which saves the chosen subtitles without the video.
- A download's number of connections, changed in its details while it runs, takes effect at once.
- Deleting a download with its file sends the finished file to the Recycle Bin. Where the bin can't take it (a network or USB drive, a file too big), Windows warns before erasing it.
- The main window keeps its place on the screen after a resolution or display-scale change, so its dialogs no longer open in the old screen's corner.
- A YouTube look-up that finds no format for want of a JavaScript runtime says so and offers Node.js, in the Download video window and the browser's menu.
- A video whose site gives only the streams' bitrate (many HLS sites) shows an estimated size from the start.
- A video server that sends a file only in pieces (Bilibili's mirrors answer the whole-file request with a 403 page) is asked in pieces of 10 MB, also after a pause or a restart.
- A failed download says which server failed and how (refused, reset, not found, no answer in time), never the rest of the address. A server that never answers fails it after about a minute instead of three, and the row says why while it tries again.
- A server that is down (500, 502, 504, Cloudflare's 520 to 530) is waited out for up to 10 minutes, up to 30 seconds apart, for files and video pieces alike.
- A busy server (429, 503) no longer fails a download after about 15 seconds. While our own connections to it are open the download waits and asks again; with none open it stops after 5 minutes and resumes later from what it has.
- The download button over a video fades again in full screen after a key press (F on YouTube): it stayed whole while the player kept the keyboard's focus.
- Release and installer builds use Cargo.lock as it is, so they ship the versions CI tested.
- Enter on a focused check box, switch or radio button presses the dialog's default button only: it also ticked the box, so the dialog closed and the tick was lost. Enter on a focused button presses that button only.
- The browser settings have their own tab in Options, "Browser": taking downloads, the video button, starting immediately and small files.

## [0.8.5]

- Looking a video up ahead costs less: it starts after 2.5 s on the video (a video left sooner is not looked up), yt-dlp runs below normal priority, and the popup has a "Find qualities ahead" switch.
- The popup's Settings and the app's Options share the same settings, changed from either side: "Take downloads from the browser" (the popup's switch used to pause one browser only), "Leave small files to the browser", and a new switch for the video button on all sites. Videos taken with the video button are not held to the size.
- With "Take downloads from the browser" off, the video button stays; it has its own switch.
- The video button's menu has no "Button settings..." any more: it opened the app.
- The video button's qualities list opens at once on a video's own page: the video is looked up as soon as it plays or has its size, with the tab in front, instead of once the pointer reaches it. On YouTube, moving to another video and opening the list a few seconds later took 3.5 to 3.6 s before and now takes 3 to 7 ms. Private windows, previews, feeds, embedded players and sites where the button is off are not looked up ahead.
- A YouTube video that starts with an ad is looked up once, not again when the ad ends.
- The right-click menu on a video in a feed downloads that video's post, as the button does on its own page, not whatever stream the feed loaded last.
- The video button's menu is shorter: its quality filters sit behind a Filter chip (shown at once while one keeps less), and hiding, full screen and Never on this site behind one Button options item.
- The video button can't be moved any more: the grip, dragging and its menu's "Put the button back in its corner" are gone, and its close button shows only while the pointer or the keyboard is on it.
- The popup's Settings keep only what the button's menu doesn't have (taking downloads, the button's look); its header shows a dot when connected and words only when something needs saying.
- The switch for the video button on the current site sits under the popup's header, seen from both tabs.
- Over previews (a feed's or a list's videos on Facebook, X, Instagram, LinkedIn, Reddit, TikTok, YouTube's home and search, YouTube's hover previews, a thumbnail's preview inside a link) the download button comes only once the pointer has stayed on the video a second, so passing over a page of many videos shows nothing.
- The download button has one place: inside the video's top right corner, on every page; it no longer moves above or under the player or away from the page's own controls, and spots it was dragged to earlier are ignored.
- The right-click menu has its download item over a video the page covers with a layer of its own (X, Instagram), not only over a bare video.
- The popup's "title before the file name" switch is gone with the media list, along with the code that only the list used.
- The download button over videos has three looks, chosen in the popup's Settings: Full (its words and the quality one click gets), Reduced (its words only) and Minimal (the logo and the menu's arrow).
- The toolbar popup is shorter and has two tabs, Downloads and Settings: This page and its media list are gone, and so is the header's gear. Settings ends like Downloads, with Help (the project's issues) and Open Custom Download Manager at the bottom, and shows the last download left to the browser.
- The corner cards' buttons share the card's width equally, each word centred in its share, with a thin line between them as in the main window's toolbar. A finished file is dragged out by its type tile (PDF, ZIP), and the separate grip is gone.
- The speed limit beside the total speed is shown only: clicking or right-clicking it no longer turns it on or off or opens its settings (Options > Limit all downloads does).

## [0.8.4]

- The Speed and Time left columns are wider, so "4 h 25 min +73" and "123.4 MB/s" fit without touching.
- The queue card's progress bar is amber, like the rest of the app; the last blue colour is gone.
- The search box and its Ctrl+K and Ctrl+F are gone, and with them the list's filter by name, the commands listed under the box and adding a link by typing it there. Add magnet link and Download video from a page are in the File menu, beside Add link and Open torrent file.
- Options is a menu now: Limit all downloads, Speed limit settings, Theme and Advanced (the Options window). The Tools menu is gone; its items moved there, and File no longer has Options.
- The toolbar's Resume all and Stop all are one button: Pause while something runs or waits to start, else Resume. The queue's button reads Start queue, Pause queue while it runs, Resume queue after a pause, and Start queue again once it ended. The Tasks menu uses the same words.
- Bulk add, at the bottom left of the Add download window, takes many links, one on each line, into one folder: Download now or Later (the queue). Torrents and video pages in the list go on to their own windows.
- A download added with Later shows its real name and size in the list at once, not only after it starts: its server is asked in the background when the address alone doesn't name the file.
- Downloads waiting in the queue are in one soft frame as a run, not each in its own bright outline. Add download and Bulk add have a Clear button that empties what was typed.
- The queue is one card in the list, framed in a faint, see-through line one pixel wide. Its tick box selects or clears all the queue's downloads, even shut; its arrow opens them under it, stepped in inside the same frame. It shows how many files it holds, the next one, the total size and how many are done; Speed is the speed of all the files coming in, Time left when all the files not done are finished at that speed, and Added when the first one was added. It stands where the list's order puts its first download, so a download added after the queue is above it. The line above the list's titles is gone.
- The queue's files at a time and delayed start are in the Tasks menu (Files at a time, Start queue in), no longer in a row under the card.

- The title bar has no band above it any more: the resizable windows' client is the whole window (their edges still size them), and no window has the system's border line round it.

- Update installs without a setup window: Update downloads and checks the setup, runs it silently and CDM restarts as the new version. A setup that cannot close CDM in time stops and leaves it running; one that fails after CDM quit starts the old version again, which says the update failed and where the setup's log is.

## [0.8.3]

- Square check boxes, radio buttons and switches (amber when on), menus lit by an amber bar and amber words instead of a fill, dialogs' lists between two lines, a flat queue line, and no round shapes left in the main window.
- The flat look reaches every window: Options, Add download, Details and the cards have words for buttons (amber for the main action), underlined text boxes, tabs with an amber underline, square switches, settings between hairlines, and no rounded corners left. The popup's menu and questions in the extension are flat too.

## [0.8.2]

- The browser extension's popup uses Inter too (bundled, Latin).
- The browser extension's popup in the same flat look: sharp corners, words instead of buttons, amber underline on the open tab, lines between downloads.
- A flatter main window with sharp corners: Options in the menu bar, one toolbar row with the speed readout at its right, the filters, type and Clear finished in a footer, a search with only an underline, and the selected row marked by an amber bar.
- A tighter main window: shorter header, toolbar, rows and column titles, and a smaller first size (880 × 550, at least 800 × 480).
- The browser extension's popup lists the newest 10 downloads, without search and filters (CDM's window has them).
- The interface font is Inter, drawn smooth (no pixel snapping), instead of Segoe UI. Figures in columns keep Segoe's equal-width digits.

## [0.8.1]

- A newer version is told by a card in the corner, with Update (an installed copy downloads its setup, checks it and runs it) or Download (opens the release page). Help → Update to the new version does the same.
- Add download is the one place to add anything. A magnet link, a .torrent or a video's page typed into it is known (a line says so) and Next goes on to the window that picks the files or the quality. File → Add magnet link and Download video from a page are gone from the menu.
- The first start no longer opens a setup window by itself, and the browser extension's offer a week later no longer opens a window: a card in the corner offers each, and Set up opens the one setup window. Help → Set up video and browser opens it any time.
- Download video of a playlist no longer asks "Add many downloads" before it adds more than 500: the button says how many it adds ("Download 12 videos").
- A torrent's Files and Add trackers no longer open windows of their own: Torrent → Files opens the download's window, whose Info tab lists the files with their tick boxes, and Add trackers is a box in its Settings tab.
- Start in → Custom and Speed limit → Custom no longer open a window: the number is asked for in a row under the toolbar, or in the download's own Settings tab for its speed limit.
- A click on the notification area icon shows the running downloads as cards in the corner (the same cards a started download gets), and a second click hides them. The icon's own downloads panel is gone.
- What the app tells (a move that was refused, a file that could not be deleted) and "Download again?" are cards in the corner panel, not windows. A card goes by itself after a while.
- Removing downloads from the list no longer opens a question: the rows go at once and the footer's Undo brings them back. The question stays where something would be lost (files from the disk, an unfinished download's part). "Ask before deleting" is gone from Options.
- Add link opens an Add download window with the address (filled from the clipboard when it holds a link), the folder and an optional file name; Download now starts it, Later lets it wait in the queue.
- New main window layout: a menu bar (File, Tasks, Tools, Help) with the search box at its end, a toolbar with icons for the whole-list commands and the total speed, and a table with a tick box column and Name, Size, Status (with a thin progress bar), Speed, Time left and Added columns in tighter rows.
- A download opens in its own window on a double-click (an unfinished one; a finished one opens its file): its progress, facts, connections and its own speed limit and connection count. The side panel is gone, so the list uses the whole width, and Delete asks in a small window.
- Quieter main window: labels and column titles in sentence case, filters and the selected row in neutral tones (amber is kept for the main action, the speed trace and progress), filter chips with the same corners as buttons, and times without a zero unit (`5 h`, not `5 h 0 min`).
- Options → Downloads: "Connections per download" (1 to 32, default 8). A download's own setting still wins.
- Delete is one command. Options has "Delete also deletes the file" (off by default; when on, deleting files is always asked first). Delete with files and Shift+Delete are gone.
- Options → Speed: "Share the speed equally". While two or more downloads run, each file download is held to an equal part of the speed you have; one whose server is slower leaves its part to the others. Off by default, and not used together with a limit for all downloads.
- Double-clicking the title bar no longer maximizes the window. Minimize minimizes to the taskbar (the old "minimize to the notification area" option is off again until you turn it on).
- The speed limit for all downloads is a small line under the total speed (click turns it on or off); the button at the bottom right and the menu entry are gone. The three-line menu holds only the app's own switches: When all downloads finish, Theme, Options, Check for updates, Exit.
- Ctrl+V on the list no longer adds the clipboard's links, and pasting a link into the search box only fills it; Enter downloads it. Add link still reads the clipboard.
- Queue: choose how many files download at once (1 to 16); Start in has a Custom choice, for the queue and for single downloads. Queued downloads have a coloured outline, and a download with its own speed limit shows its speed in amber.
- Right-click on the blank space of the list opens its menu also when the list has downloads. The thin lighter line round the window is gone.

## [0.8.0]

- CDM's own requests no longer use the system proxy; downloads and torrent trackers connect directly.
- The windows draw their own title bar. In the main window, the menu is at the start of the header and Minimize and Close at its end.
- The three-line button opens a short menu: Add link, Download video, Open torrent (a file or a magnet link), Resume all, Stop all, Clear finished, Speed limit, When all downloads finish, Theme, Options, Check for updates and Exit.
- Run over an installed copy, the setup is an update: it keeps your choices and has one Update button.
- Delete on a running download cancels it and removes it with its part file, without asking. Deleting an unfinished download takes its part file too; a torrent's data stays. Delete with files on a running download asks first, then cancels it and deletes its files, a torrent's data too.
- The delete question says what each button does: Remove from list, Delete file too, Cancel. Clear finished can be undone for a few seconds.
- Enter in the search box only searches; a command runs when the arrow keys picked it.
- Speeds are shorter and steadier: 795 KB/s, 3.9 MB/s.
- A torrent's speed and time left follow what its peers send, not the whole pieces finished. A new speed limit shows at once, and the Speed limit button is under the progress bar.
- The download window is gone. A double click on an unfinished download selects it, and the panel on the right shows it: its status, speed and time left, a failure's whole reason (selectable) with Open in browser and Refresh address, and a torrent's files to tick in or out.
- The panel's Stop button reads Stop and save for a live recording and Stop and keep for an endless stream. A torrent shows what it shared and its peers there; its Peers, Trackers and Pieces views are gone.
- The tray's Downloads in progress opens the main window with that download selected.
- Escape in the search box clears it.
- "When queue ends" is now "When all downloads finish" in the three-line menu: Do nothing, Exit, Sleep or Turn off the computer. It acts once, when the last running download (or torrent) finishes and nothing waits to start, and not when you stop or delete the last one yourself. Sleep and Turn off show a 30 second countdown you can cancel. It goes back to Do nothing afterwards and after a restart; while it is set, the footer shows it and a click there turns it off.
- A download that never started says Waiting (and its size), with no 0 Bytes, dash or empty bar, and its button says Start.
- Delete in a row's menus works on a running download as the Delete key does, and the row's three dots have Stop and Resume.
- A video page's link (a YouTube watch address) pasted, dropped or given to `/d` opens Download video and looks the page up, instead of saving the web page as a file.
- An Add link button beside the search box, and Ctrl+V on the list, add the links in the clipboard (magnet links and .torrent paths too).
- The speed limit is one limit for all downloads together, torrents and videos included (500 KB/s unless you set another); the limit for one file and "Turn the limiter on at startup" are gone, and on or off is kept as you left it. If your limit for all downloads was on, it stays on. The footer shows it (Limit 500 KB/s or No limit): a click turns it on or off, a right-click opens its settings.
- Options has five tabs. Torrents has: keep sharing after they finish (off), an upload speed limit (none), opening a port on the router (UPnP) and opening magnet links and .torrent files. "Ask before deleting" says what Delete does to running and unfinished downloads.
- CDM no longer asks the router to open a port for torrents unless you turn that on, also when you had an earlier version.
- The tray's Downloads in progress looks like the main list: the same file type tile, sizes (12.00 MB of 200.00 MB), speeds and bar.
- The list's column heads and the panel's labels are larger and easier to read, in dark and light.
- The welcome's video helpers step is short: what they are, their size, and one Download them button.
- Closing the welcome no longer brings the Add to your browser window at the next start; it is offered again a week after it was last closed.
- A type filter beside the File head shows only Video, Music, Documents, Programs, Compressed or Other files; it works with All, Unfinished, Finished, Queue and the search.
- The extension build also writes a Chrome Web Store package (cdm-chromium-store.zip, without the manifest's key).
- Update in an installed copy downloads the new setup from GitHub, checks it against the release's checksums and runs it; it never runs without the button. Portable and zip copies still open the release page.
- Start later: the queue bar's Start in… and a download's Start in (its three dots) wait 30 minutes, 1, 2 or 4 hours, then start. The row or the queue bar says when (Starts in 1 h 59 min) with a Cancel; starting by hand or deleting clears it. It works while CDM runs and is not kept over a restart; a time passed while the computer slept starts on waking.
- An update from the setup no longer turns torrent file and magnet link handling or Start with Windows back on after you turned them off in the app.
- A link pasted into the search box is added once, not twice.
- "When all downloads finish" waits for downloads about to start by themselves: a video waiting for its place, a queue whose site asked it to wait, a restart for a new speed limit.
- Stop all also cancels Start later.
- If the update's setup cannot start (blocked, or its window was cancelled), Update says why and can be pressed again.
- Clear finished with a type filter or a search on clears only the finished downloads shown.
- A stopped torrent's files are listed in the panel, with the same tick boxes.
- At the smallest window size the title gives way to the search box.
- A download can have its own speed limit: right-click → Speed limit (No limit, 100 KB/s, 500 KB/s, 1 MB/s, 5 MB/s or Custom... in KB/s or MB/s), for several selected at once, or from the panel's Speed limit button. It applies at once to a running download, is kept after a restart, and works for files, videos and torrents. The limit for all downloads stays the ceiling, and what a limited download leaves goes to the others.
- Downloads share the limit for all downloads evenly, also one started while the others already use all of it.
- While a delayed start waits (the queue's or one download's), the computer does not go to sleep by itself; you can still put it to sleep, restart or shut it down.

## [0.7.0]

- Notification cards come on the screen the pointer is on.
- A video with dubbed sound is offered in its original sound, not in a dub, and no longer as a picture without sound.
- Browser extension, both from Mister Download Manager: the video button moves only by its six-dot grip (the rest downloads), and it shows over an embedded YouTube player that a page covers with its own layer.
- From Mister Download Manager: a busy computer (processors saturated by other programs) no longer gets its graphics API passed over for a week because the first frame came late; that wait counts a sixth while they are saturated.
- From Mister Download Manager: the window no longer hangs for good when Explorer restarts and announces its taskbar twice (winit fix).
- From Mister Download Manager: a download whose address expired, on any site, is renewed from the page it was started from when that page lists the same file again.
- From Mister Download Manager: a CDN whose servers each keep their own copy of a file, under their own dates and with no ETag, no longer stops a resume as a changed file; the copies' bytes are compared and, if the same, the download goes on.
- From Mister Download Manager: a file name cut to fit its path is never empty and never a Windows device name (CON, NUL, COM1...).
- From Mister Download Manager, downloads: one quiet connection no longer holds up the end; a server's connection limit is no longer learned too low; an answer cut short is not called complete; a compressed answer is saved uncompressed; a download sent by a form recovers.
- From Mister Download Manager, sites: a link behind a bot check goes on from the browser's final address; iCloud and MediaFire links work; WeTransfer links download directly; a hash-like file name gives way to the page title.
- From Mister Download Manager, videos: DASH streams list their qualities quickly, and HLS videos of fMP4 pieces can be seeked.
- From Mister Download Manager, the app: fast downloads hold about 32 MB instead of 256 MB; memory is given back while minimized; torrents pick another port when theirs is taken; moving several downloads no longer freezes the window.

## [0.6.0]

The first release of Custom Download Manager.

- Paste a link into the search box (or type it and press Enter) to download it.
- CDM says when GitHub has a newer version (Options → General).

- Dialogs open over the main window again, on its screen. Each setting in Options is a card with an icon.

- Options → Downloads has "Start downloads immediately" (it replaces "Ask where to save each browser download") and "Leave small files to the browser", with a size in KB, MB or GB.

- Sign-in and bot check errors on videos no longer point to a setting that does not exist. Unused code, the unreachable proxy support among it, is gone.

- Delete asks in its own button instead of a window ("Ask before deleting" in Options turns it off). Notification cards look like the list, with a hand to drag the file by.

- A failed download says Retry, and its window shows the whole error. The extension writes numbers in English.

### Added

- **Sort by a column head** in the download list: up, down, then back to the order of addition.
- **Clear finished downloads from the list** (Options): as the window closes, after an hour or
  after a day. The files stay.
- **Options in tabs**, behind a three-line button, with the speed limit and torrent settings
  in it. The search box lists only things to do now.
- **Added and Finished columns** in a wide enough list, and both times beside the selected one.
- **Clear finished** beside Stop all, as in the extension.
- **A deleted file shows in the list** (struck through); opening it does nothing.
- The right-click menu (the download) and the three dots (its file) are apart, and both may
  reach past the window. The commands under the search box can be clicked.

### Changed

- **A simpler app.** One language (English), Windows only, one browser extension for Chromium
  browsers that is loaded unpacked (Developer mode, Load unpacked).
- **App and extension share one look:** warm anthracite, one amber, Segoe UI, filter chips over
  the download list and a menu behind each row's three dots.
- **The native host is named `com.customdownloadmanager.host`.** Run Set it up once after the update.

### Removed

- Checking for and installing CDM's own updates.
- Firefox, Safari, the browser stores' listings, macOS, Linux and Android, the MCP server, the
  global hotkey, hidden settings, proxy scripts (PAC), custom DNS, the crash reporter, rename
  while downloading, moving unfinished downloads, the translation layer, and the fine settings of
  video and torrents.
