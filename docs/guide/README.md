# Using Inline

Inline keeps one set of guidance that every AI tool you use follows, and a place beside it for your notes,
pictures, boards and the agents working for you. It runs on Windows 10 and 11, for one user, without admin rights.
It never calls an AI model. It goes online by itself for one thing, to ask GitHub once a day for a newer version, and you
can turn that off ([Updates](#updates)).

- [Install](#install)
- [The first start](#the-first-start)
- [The sidebar](#the-sidebar)
- [Taking things back, and finding them](#taking-things-back-and-finding-them)
- [The Quick note](#the-quick-note)
- [Notes](#notes)
- [Boards](#boards)
- [Connect your AI tools](#connect-your-ai-tools)
- [Updates](#updates)
- [A portable copy](#a-portable-copy)
- [Where your files are](#where-your-files-are)
- [Copies of the vault](#copies-of-the-vault)
- [Set up someone else's Inline](#set-up-someone-elses-inline)
- [If Inline stops unexpectedly](#if-inline-stops-unexpectedly)
- [Uninstall](#uninstall)

## Install

Get `Inline-Setup-<version>.exe` from [Releases](https://github.com/qwoish/inline/releases/latest), run it and say yes. Setup:

- puts Inline in `%LOCALAPPDATA%\Programs\Inline` (Inline, `inl`, the font licences and the uninstaller);
- adds Inline to the Start menu;
- puts that folder on your PATH, so `inl` works in any terminal you open from now on;
- adds Inline to Windows' Installed apps.

It never touches your vault or settings. Setup isn't signed yet, so Windows SmartScreen may warn the first time:
choose **More info**, then **Run anyway**.

Running Setup again over an installed Inline updates it; one older than what's installed is refused. An open Inline is
asked to save and quit first (one from before 0.11.1 you quit yourself, from its icon by the clock). For scripts:
`Inline-Setup-<version>.exe --quiet --no-launch` asks nothing and says how it went in its exit code.

## The first start

The first time Inline opens, a short tour walks through it: your profiles, connecting your AI tools, catching things
from anywhere, Knock, your library, and where your files are. Skip or Esc leaves at any point. To see it again:
**Settings › General › Show the tour again**.

## References

A reference is a picture or a short clip that agents work from. They're on a profile's **References** tab.

- **Add** them with **Add › Reference**, by pasting, or by dropping files on the profile. The card takes a few words if you like, and
  **Liked** or **Disliked** makes it a rule about your taste instead. Pick many at once and they come one after another, or **Add all**.
- **Clips:** a video of ten minutes or less (it needs ffmpeg on your PC). Agents read its frames with their times; you see it play. Of one over
  100 MB, Inline keeps a smaller copy. Yours stays as it is.
- **Say what it is.** Open a reference and write a few words. If you want, tap what you like about it, like **Shape** or **Light**. Agents are told
  your words count most. **Describe** takes you through every reference without words: Enter saves and shows the next one.
- Agents get all of a profile's references: yours with words and the newest in full, the others by name.

## Closing and quitting

The window's X puts Inline away by the clock, so its hotkeys and Quick capture keep working. The Show hotkey, its icon
there or the Start menu brings it back as you left it. To end it, right-click the icon and pick **Quit**. If something
you wrote can't be saved, Inline shows it to you first.

## The sidebar

A profile with references shows one of them as its cover, and a project shows what's on its board. Point at it and it turns through
the others. Bookmark it and it becomes a wide cover at the top of its group: fold the group, and only those stay.

- **Move** anything: hold it with the left button and drag. A heading takes what's under it along.
- **Open one in a tab** by dragging it up onto the tabs. It lands between the two you hold it over.
- **Keep a plugin there** by dragging its card from the Plugins page, or from Home, onto the sidebar. **Hide** takes it out again.
- **Bookmark** a project, a profile or a plugin from its right-click menu. It goes to the top of its group and stays there
  when you fold the group.
- **Fold** a group, or a profile with others inside it, with the arrow at its name.
- **Your own categories:** the **+** at the sidebar's foot makes one, and you name it. Its **+** makes a board, a note, a
  profile or a project in it, or finds something you have. You can also right-click anything and pick **Put in a category**. Removing a
  category leaves what's in it where it was.
- **Inline's icon** in the taskbar, the tray and Start is light or dark: Settings › Appearance.
- **The Library** has Knock, Notes, Saved, Boards, Spellbook, Plugins and History. Settings › Appearance turns each on or off, and has the
  bigger keys if you like those more. `Ctrl+K` finds a hidden page all the same.
- **Hide** anything from its right-click menu. To get it back, right-click empty space in the sidebar, pick **Show
  hidden** and click it.

## Taking things back, and finding them

- **`Ctrl+Z`** takes back the last thing you did, wherever you are, and **`Ctrl+Shift+Z`** or `Ctrl+Y` does it again. In a note, on a
  board, in the player and in Snip & mark up it's that page's own. It never touches what an agent did.
- **History**, in the Library, has everything that happened, by day. Point at a line for Undo. **Deleted** has what was removed
  or archived, with Put back, and **Declined** what you turned down.
- **`Ctrl+F`** finds words in a note, on a board and in Saved, and a day or a time in the Clipboard.
- **`Ctrl+Shift+T`** opens the last tab you closed. Drag a tab to move it.
- Every key is listed in Settings › Hotkeys.

`Ctrl+K` also does things: type "snip", "backup", "new board" or the name of any setting.

## The Quick note

`Ctrl+Alt+N` opens a small box over whatever you're doing (Settings › Hotkeys changes the key). Write in it, click other
things, and it stays on top. It's kept in Notes as you type. The same key, Esc or × puts it away; **Start a new one** begins
another and leaves this one in Notes.

Press Inline's Snip hotkey and the screen stops: drag over a part, click a window, or press Enter for the whole screen. Esc
leaves it. The snip goes to your clipboard, and while the Quick note is up it also lands where you're writing:
`I don't like this text "image.png"`. **Copy all** gives the text with each picture's place on your PC, ready to paste to an
agent that runs here. With the note away nothing opens; hold **Shift** as you take the
snip to write about it in Quick capture. Settings › Capture › **Write about a snip** opens it every time. The Snip hotkey is off until you pick a key in
Settings › Hotkeys, where every other hotkey is too: Go to anything, Quick capture, Knock, the Inbox, the Clipboard and pausing
a recording. The keys that work inside Inline are listed under them.

## Notes

A note shows what you wrote without Markdown's marks: bold is bold and a heading is big, with no `#` or `**`. The eye in the
bar above the page shows the marks again, and Settings › Notes keeps them that way.

**Remind me…** in a note's `…` menu brings it back on a day and at a time. Windows says so, with **Done** and **In an hour**, while
Inline runs or sits in the tray. One that came while Inline was closed is said when it starts.

## The Spellbook

A place in the Library for words that help you ask for things, each with what it means. You see light falling through trees and
want it again: save it as *god rays*, with a picture.

**Wall** shows the pictures, **Dictionary** the words A to Z. Type in the field to find one; Enter adds it when it isn't there. Click a word
for its own page: **Copy** puts it on your clipboard, and a picture you drop or paste there belongs to it. Drop a picture on the wall to
start a new word with it. In Saved and References, a right-click offers **Put in the Spellbook**. Agents can save words for you, with pictures and tags, and look yours up
(`inl word add "god rays" --means "…" --tag light --picture rays.png`, or a whole list with `inl word import words.json`). If you don't want it, turn it off in Settings › Appearance.

## How projects, profiles and boards go together

- A **profile** is how you like one kind of work done, in every project. A **project** is one thing you're making. A **board** is ground to lay pictures and notes on.
- **A project reads profiles.** On its page, **Choose** beside "Agents here also read" lists them all: tick the ones that fit. Main is always read. A profile has the same
  list from its side: **Projects that read this**.
- **A board belongs to a project or a profile, or to nothing.** Right-click it, then **Choose where it belongs**. Every project has one of its own on its Board tab.
- **References for one project** go on that project: **Add**, then Reference, or drop or paste pictures on its page. Agents see them when they start there, and the
  project shows them in the sidebar instead of its letter. References for every project of a kind go on the profile.

## Agents that talk to each other

Two agents on this PC can write to each other through Inline, also from different accounts or apps, as long as both are connected to it. Each takes a name when it
starts (`inl agent start lead`), and is told who else is working.

**In Claude Code a message wakes the agent by itself**, also after its turn has ended. It has nothing to start, and nothing is used while it waits. Waking a long chat costs
more than the message, because the agent reads all of it again, so Inline does it as seldom as it can: messages that come close together arrive as one, always whole; a message
to anyone wakes one chat, and the next one only when nobody answered for a minute; and agents that woke a chat 30 times in an hour wait a while. Yours always goes
through, and brings what was held along. If you connected Claude Code before 0.29.0, press **Update connection** in Settings › Agents once for this.

**Other tools:** the agent keeps `inl msg wait` running in the background and stops. When someone writes to it, the wait ends, it wakes, answers, and starts the wait again.
You can tell any agent: "take a name in Inline and wait for messages."
An app that can't run commands in the background (a plain chat) can still send and read messages, but nothing wakes it.

**Knock shows who's here.** Every agent that starts on this PC stands there as a little animal, also before it has a name. Behind a laptop: working. Waving: it needs you, and
what it needs is right under the room. Asleep: it waits for a message. Holding a tick: finished. Click one to read and write with it; on its page, a click on the animal gives it another.

## An orchestrator for a project

If you have one agent you talk a whole project through with, give it a name: **Orchestrator** at the top right of the project's page. The next
chat in that project's folder takes the name and goes on as the same one. It writes its own rules and says which files it keeps true, in
`knowledge/LEAD.md` in the project; click its name to see them, what it's on, and how old each file is. Agents can do it too:
`inl project lead Jev`.

## Skills

Skills are folders your AI tools read by themselves, and each tool only sees its own. **Plugins › Skills** has all of them, sorted into groups.

- **Find one** by saying what you need, such as *make a video*. The best answer comes first.
- **Link it to a profile** with **+ Profile**: every agent that loads that profile is then told about it, whatever tool it runs in.
- **Copy** gives you a line to paste to an agent, so it uses that skill now.
- **Use it for** is a note in your own words, which agents read too. **Group** moves it, or makes a group of your own.
- **New or changed** comes up when a skill arrived or was changed since you last looked, whoever did it, and Windows says so once. The sheet
  says what's inside, such as how many scripts an agent could run. That's a fact and no verdict: many good skills have scripts.

Inline never changes the skills themselves. Agents can do all of this with `inl skill` (`inl skill list video`, `inl skill set impeccable --link ui`).

## Boards

- **Drag open ground** to move the board. **Select** (`V`) in the bar at the foot draws a box to select with, and so does
  Shift with a drag. `Ctrl+A` selects everything, and `M` or Esc goes back to moving.
- **Right-click** what you selected to copy, duplicate, line up, tidy into rows, bring to the front, send to the back or lock it.
- **`Ctrl+C`** copies one picture as itself and more than one as a single sharp picture. On another board, `Ctrl+V` puts down the
  things themselves. **Copy as files** gives every picture on its own.
- **Bigger words:** pull a corner of the text, press `Ctrl+Shift+>`, or type a number beside S, M, L and XL.
- **Crop** a picture from its right-click menu. The original stays whole.
- **References**, in the bar at the foot, opens your profiles' pictures and Saved at the side. Drag them on one by one, or put them
  all on.
- **Drag a picture out** of the window into another app. From Saved, References and the Clipboard that works too.
- **A profile's own boards** are on its **Boards** tab. Make one there, from **Add**, or with a right-click on the profile.
- **Edit** on a picture, or **Draw on it**, opens it on your board Drawings, with the pen ready.

## Connect your AI tools

Connecting makes a tool read your profiles at the start of every chat, and gives it Inline's tools (search, load a
profile, add a rule and so on). Inline shows the exact change first and keeps a copy of every file it changes, next to
it, named `<file>.inline-backup-<time>`.

- **In the app:** step 2 of the tour ticks the tools it finds on this PC; replay the tour to do it later. **Settings ›
  Agents** connects Claude Code and copies what connects the others.
- **In a terminal:** each command prints the change; add `--yes` to make it.

| Tool | Command | What changes |
|---|---|---|
| Claude Code | `inl setup claude-code` | Inline's MCP server, and hooks that give every session Main and wake its agent when a message comes |
| Codex | `inl setup codex` | `[mcp_servers.inline]` in `~\.codex\config.toml`, and a short block in `~\.codex\AGENTS.md` |
| Cursor | `inl setup cursor` | `inline` under `mcpServers` in `~\.cursor\mcp.json` |
| Any MCP tool | `inl setup mcp-snippet` | Nothing: prints the block to paste into its MCP settings |
| A project's agents | `inl setup agents-md <folder>` | A short "run inl start first" block in `<folder>\AGENTS.md` |

Restart the tool afterwards so it reads its settings again. To take Inline out of one, use **Disconnect** in Settings › Agents,
or `inl setup remove claude-code`, `codex`, `cursor` or `agents-md <folder>`.

From then on:

- **What an agent saves** comes to you as a Windows notification with **Accept** and **Decline**; the agent doesn't ask in the
  chat. Not at your PC? It waits in the Inbox. Nothing counts before you accept it. When an agent says it heard
  it from you, the Inbox shows the words it says you said. What you decline is gone. Several at once are one notification. The
  Inbox says **Do** or **Don't** on each and groups them by where they go; **Accept all** takes a whole group. Agents can't
  accept anything themselves, take your rules out or undo what you did. Settings › Agents › "Tell me when an agent saves something" turns them off.
- **Private** on a note means Inline doesn't give it to agents. It's still a file in your vault, so a program that can read
  your files can read it. Keep passwords somewhere else.
- **In a folder Inline doesn't know,** the agent asks once whether to make it a project. Say yes and it fills in what the
  project is for; say no, or nothing, and it isn't asked again. `inl project draft <folder>` makes it one later.
- **A new project comes with a board**, with frames for references, designs, work in progress and documents. Agents put what
  they want you to see there, and can open a tab for you behind the one you're on (`inl show board:<name>`).
- **Copying from a board:** click a picture and press `Ctrl+C`, then paste it anywhere. Several come along as one picture.
- **Anything has a short id**, such as `#7k2m`. A picture's **Copy #7k2m** button, on a board or opened, copies it; tell an
  agent "use #7k2m for the loading screen" and it opens that one. Copying a private picture's id shares it, and **Keep
  private** takes that back.
- **A project's own notes** (`knowledge\`, or an older `HANDOFF.md`) are named at the start of each chat, with a word when one
  has grown a good bit too long or fallen behind, and how far to shorten it. After Claude Code compacts a chat, it's told to read them again.
- **What a chat reads at its start always fits.** Claude Code shows an agent only the first bit of a longer text, so Inline gives it in two:
  Main, then its name, the project and its messages with whatever of Main didn't fit in the first. That's room for a Main of about 17,000
  characters. Longer still, and the last line says which parts to read next.
- **Nothing is read twice.** A chat you open again gets only what's new, and a profile it read before comes back as one line until
  something in it changes, or until the chat is compacted.

## The plugins that come with it

They're under Plugins; Settings › Plugins turns each off.

- **Accounts:** which account is where. Type "Claude" and its email, and the logo comes by itself. Notes go with each,
  such as "use this one for audits". An agent sees an account only when you turn that on for it. Don't put passwords in
  it: Inline refuses what looks like one.
- **Unmade with AI:** drop pictures on it to take the hidden "made with AI" label out. The clean copy is saved beside the
  original as `name clean.png`, and a click on the picture copies it.
- **Recorder:** records a display into `Videos\Inline`, and Saved › Recordings shows the clips. `Ctrl+Alt+R` starts and
  stops it from anywhere (Settings › Hotkeys changes that). Pick the frame rate, a countdown, whose sound it takes and
  which apps it leaves out. While it records, a small timer stands in the screen's corner that the video doesn't show:
  point at it to pause, stop or change any of that.
  - **Playing and cutting:** click a clip in Saved › Recordings. Space plays. Drag the red line, press `B` to cut there, point at
    a piece and click **Drop**, then **Save as new video**. The first video stays as it is.
- **Skills:** every skill your AI tools have, see [Skills](#skills).
- **PC Inspector:** what starts with your PC, also what Windows' own list leaves out: background services, scheduled tasks and store apps. Click
  one to see what it is, who made it and what happens when it's off. Its switch turns it off or on again, nothing is ever removed, and you can switch several without waiting for each. Windows
  asks you first for the ones that belong to the whole PC. What your PC needs isn't listed, so you can't stop it by accident: Windows' own
  services, drivers (NVIDIA, sound, Bluetooth), virus protection and what a VPN or your network hangs on. A few of the rest can only be changed in Windows' own Settings, which it opens. Windows says so when something new
  starts to start with your PC, or when something you switched off is back. **What's running** has your memory by app, and which app opened it.
- **Ghost:** floats over every other app, and isn't in your recordings unless you want it there. `Ctrl+Alt+O` shows it and puts it away.
  - **Picture:** drop one on the page, choose one or click one you copied. Set how solid it is and its size, then drag it where you want it;
    the wheel makes it bigger or smaller. With **Clicks go through it** you work in what's under it, such as Blender. The key puts it away then.
  - **Script:** paste what you want to say. It scrolls by itself at your speed; point at it to start, wait or go back to the top.
  - A game in exclusive fullscreen draws over it. In a borderless window it shows.
- **Colours:** `Ctrl+Alt+P`, then click a colour anywhere on the screen. The arrows move a pixel at a time. It's copied as `#hex` and kept on the
  page, where a click copies it again. Name it, or give it to a project: its agents are told those colours when a chat starts.
- **Clipboard:** the pictures you copied. Click one to see it big: the wheel zooms, dragging moves it, `←` and `→` go to the next. Press
  `Select` at the top (or hold `Shift` or `Ctrl`) to pick several, then copy them together, put them on a board or keep them
  as references of a project or a profile, from the bar at the foot. They're kept in the vault for 30 days. Ones a program marks
  as private, as password managers do, never are. Settings › Capture › "Keep pictures you copy" turns it off.

## Drag pictures into another app

Drag a picture out of the Clipboard, Saved, References, the Spellbook or a board, into a chat, a browser or a folder. For several, hold
`Ctrl` and click each one (or `Shift` for a row of them), then drag any of them: they all come along. Clipboard keeps the screenshots you
take while you play, so that's the place to pick them from. The other app gets copies, with what you drew on them, and nothing leaves Inline.

## Updates

Once a day Inline asks GitHub for the newest version number, and says once when there's a newer one. **Update to
<version> and restart**, in **Settings › About › Updates**, downloads the setup, checks it, makes a copy of your vault, then
hands over to the setup, which waits for Inline to close, updates it and opens it again.

- **Before the first time,** Inline tells you, in the tour or in a line at the bottom right. It asks a day later at the earliest.
- **What goes along** is the address of the file and the word "Inline": no version, no account, nothing from your vault. GitHub
  sees your internet address, as every website does.
- **Off** stops it. Pressed during a download, it stops that too.
- **Only a signed release counts.** Its version, the setup's name and SHA-256 are signed with a key that isn't on GitHub, so
  another file put on the page is refused and nothing changes.
- A portable copy says there's a newer version and opens the download page.

**From a folder** goes without the internet, for a shared folder or one OneDrive syncs:

1. Put a release in the folder: `Inline-Setup-<version>.exe` and `latest.json`, both from [Releases](https://github.com/qwoish/inline/releases/latest),
   or from `dist\` when you build it yourself.
2. Choose **From a folder** and pick it. Pick one only you can write to: a build of your own isn't signed, so whoever can change
   both files can have Inline run their program.

Inline looks there when it starts and once a day. A setup that doesn't match the SHA-256 in `latest.json` is refused.

## A portable copy

Unzip `Inline-<version>-portable.zip` anywhere, a USB stick included, and run `Inline.exe` from it. The file named
`portable` beside `Inline.exe` keeps everything in that folder:

- `data\` holds the settings, themes, cache and thumbnails;
- `vault\` holds the vault, unless `settings.toml` names another (see *Where your files are*);
- `vault copies\` holds the copies of the vault.

`inl.exe` beside it follows the same rule, so agents started from there reach the same vault. A portable copy doesn't
start at login, since its drive may not be there. To update it, quit Inline and unzip the newer zip over the folder;
your `data`, `vault` and copies stay. Delete the `portable` file to make it an ordinary copy that uses the usual
places.

## Where your files are

| What | Installed | Portable |
|---|---|---|
| Your vault: profiles, notes, pictures, boards | `%USERPROFILE%\Inline` | `vault\` |
| Copies of the vault | `%USERPROFILE%\Inline copies` | `vault copies\` |
| Settings and themes | `%APPDATA%\Inline\settings.toml`, `%APPDATA%\Inline\themes` | `data\` |
| What PC Inspector switched off, and how it was | `%APPDATA%\Inline\startup.json` | `data\` |
| Cache, thumbnails and the crash log (safe to delete) | `%LOCALAPPDATA%\Inline` | `data\cache`, `data\thumbs` |
| The programs | `%LOCALAPPDATA%\Programs\Inline` | beside the `portable` file |

The vault is plain files you can open, back up or sync like any other folder. **Settings › Your files** shows each place
with a button to open it.

To keep the vault somewhere else, quit Inline from its icon by the clock, move the folder, and add a line such as
`vault = 'C:\Users\you\OneDrive\Inline'` at the top of `settings.toml`. Inline, `inl` and every connected AI tool then
use that folder. If it's ever not there, such as on a drive that isn't connected, Inline lets you pick another.

## Copies of the vault

A copy is a zip of the vault without its undo history (`.inline\history`), made before every update and whenever you
ask: **Settings › Your files › Make a copy now**, or `inl snapshot` in a terminal (`--into <folder>` for somewhere
else, `--keep <n>` for how many to keep). The newest three are kept. To go back to one, quit Inline, move your vault
folder aside, and unzip the copy in its place.

**A copy every week**, in the same place in Settings, makes another one in a folder you pick, such as one on another drive. The
newest four are kept, in a folder named *Inline weekly copies*. When the drive is out, it's made once it's back.
After two weeks without one, Windows tells you.

## Set up someone else's Inline

`inl profile pack my-setup.md` writes everything your profiles hold to one file: a list of what's in it, then every rule,
guide and workflow. Read it, change what you like, and send it. On the other PC, `inl profile unpack my-setup.md` says what
it would add and replace, and `--yes` does it.

The Me profile and your quoted words stay out; `--me` and `--quotes` take them along. Pictures aren't in it.

## If Inline stops unexpectedly

Inline writes what happened to `crash.log` in its cache folder and says so the next time it starts. The log holds the
version, the time and where in Inline's code it stopped. `inl --version` says which version you have.

## Uninstall

Use **Installed apps** in Windows Settings, or run `Uninstall Inline.exe` in `%LOCALAPPDATA%\Programs\Inline`. It takes
away the programs, the Start menu entry, the PATH entry and the Installed apps entry. Claude Code, Codex and
Cursor are disconnected too, with a copy of each file it changes beside it. Your vault, its copies and your settings
stay; remove those yourself if you want them gone. So do blocks you had put in a project's `AGENTS.md`, and an entry you pasted
into another tool: `inl setup remove agents-md <folder>` takes out the first, before you uninstall.
