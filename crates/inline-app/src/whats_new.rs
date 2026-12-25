//! What each version brought, for Settings › About and the line after an update. Newest
//! first; a version nobody would notice a change in has none.

/// A version, and what's new in it.
pub const WHATS_NEW: &[(&str, &[&str])] = &[
    (
        "0.29.0",
        &[
            "Messages wake an agent in Claude Code by themselves, also after its turn has ended. It has nothing to start or keep running, and spends nothing while it waits. Connected before? Press Update connection in Settings, Agents.",
            "Messages reach an agent whole and together, so it wakes once instead of three times. Agents that keep waking each other are held back for a while. Your own messages never are.",
            "All of Main reaches an agent at its start, up to about twice as long as before.",
            "A chat you open again doesn't read Main a second time, and a profile it read before comes back as one line until something in it changes.",
        ],
    ),
    (
        "0.28.0",
        &[
            "Inline tells you when there's a newer version. Once a day it asks GitHub for the newest version number, and nothing about you or your vault goes along. Turn it off, or use a folder, in Settings, About.",
            "Update downloads the setup for you, checks that it's really from Inline, makes a copy of your vault and restarts.",
            "What an agent reads at its start names a project's four newest references and how many there are. It lists the others when it needs them.",
        ],
    ),
    (
        "0.27.0",
        &[
            "Nothing an agent saves counts before you accept it, also when it says it heard it from you. The Inbox shows the words it says you said, and only you can accept, undo your changes or share a private note.",
            "Accept and Decline are called that everywhere now.",
            "A plugin in a vault from someone else waits for you, whatever they accepted.",
            "A picture isn't kept in the Clipboard when the program you copied it in asks for that, as password managers do. To keep none at all, there's a switch in Settings, Capture.",
            "Disconnect, in Settings, Agents, takes Inline out of Claude Code, Codex or Cursor again.",
            "Inline starts on a new Windows without anything else installed, and on the N editions.",
            "Updates are near the top of About, and older versions fold away.",
            "A message reaches a Claude Code agent while it works, right after the step it's on. Connected before? Press Update connection in Settings, Agents.",
            "What an agent reads at its start always fits now: its name, the project and its messages come first, and what's left out is named with how to read it.",
            "The reminder to shorten a project's STATUS comes later, and says how far to go.",
        ],
    ),
    (
        "0.26.1",
        &[
            "Keep as reference offers your projects too: in the Clipboard, in Saved and in Quick capture. Move to, on a profile's references, can put one in a project as well.",
            "An agent's work kept as a reference is one agents see now.",
            "The wheel scrolls the page while the mouse is over a pill, a button or a bar on it.",
            "The tour has no white line around the lit part any more.",
        ],
    ),
    (
        "0.26.0",
        &[
            "Knock is a room now. Every agent that's here stands in it as a little animal: behind a laptop it's working, waving it needs you, asleep it waits for a message.",
            "Agents show up by themselves when they start on this PC, also before they have a name, and leave when their chat is closed.",
            "What agents need from you is one short list under the room, with a button for each.",
            "Click the animal on an agent's page to give it another one.",
            "After a long chat is shortened, an agent is told its own name again, so it goes on as the same one.",
        ],
    ),
    (
        "0.25.0",
        &[
            "Inline has a new icon. Settings, Appearance has a dark one too.",
            "Add on a project: references, a board or a profile. Its pictures show in the sidebar instead of a letter, and agents see them when they start there.",
            "Choose which profiles a project reads right on its page, or from the profile's side. Right-click a board to say which project or profile it belongs to.",
            "Edit project is a new page: five short parts, each with a line on what it's for.",
            "Agents can wake each other, also from another account or app: one waits in the background without using anything, and a message to it starts it again.",
            "The little white lines under a name in the sidebar are gone. The pictures still turn when you point at it.",
            "PC Inspector: switching things off no longer stalls, and one that takes long doesn't hold up the others.",
            "Drag a plugin's card onto the sidebar and it stays there, where you drop it. Drop it on the tabs to open it. Ctrl+Z takes it back out.",
            "Add on a profile starts with Reference now, and a picture you add is one unless you say otherwise. Picked several? Add all takes them in one go.",
            "Videos as references can be ten minutes long and any size: of a big one Inline keeps a smaller copy.",
            "Shutting down Windows keeps what Quit keeps: half-typed words on Home, in a note, on a board and in the Spellbook.",
            "A recording that's cut off, by a crash or the power going, still plays up to where it stopped.",
            "Moving the mouse over a GIF on a board no longer closes Inline.",
            "In a note, redo no longer brings old words back over what you wrote after an undo.",
            "A word, colour or account you removed can always come back, also after others were added. Ctrl+Z skips what can't be undone any more and says which.",
            "Settings that can't be read for a moment aren't replaced by new ones, and Windows says so when no weekly copy worked for two weeks.",
        ],
    ),
    (
        "0.24.1",
        &[
            "PC Inspector leaves out what your PC needs, such as NVIDIA's drivers, sound, virus protection and what your VPN hangs on, so you can't stop it by accident.",
        ],
    ),
    (
        "0.24.0",
        &[
            "PC Inspector, in Plugins: everything that starts with your PC, also what Windows' own list leaves out. Switch things off there, and see what uses your memory.",
            "Ghost: a see-through picture over any app to draw or build from, or a script that scrolls by itself while you record. Ctrl+Alt+O shows it and puts it away.",
            "Colours: Ctrl+Alt+P, then click any colour on your screen. It's copied and kept, and you can give it to a project so its agents use it.",
            "Skills says when a skill is new or has changed, and what's inside each one.",
        ],
    ),
    (
        "0.23.0",
        &[
            "Skills, in Plugins: every skill on your PC, sorted. Say what you need help with, link one to a profile, or copy a line that tells an agent to use it.",
            "Take several pictures out at once: hold Ctrl, click the ones you want, and drag one into any app. The bar at the foot says so now, and the Spellbook's pictures come out too.",
            "Agents can add a whole list of words to the Spellbook in one go, and one undo takes it back.",
        ],
    ),
    (
        "0.22.0",
        &[
            "The Spellbook is a wall of pictures now, and a dictionary when you'd rather read. Every word has its own page: drop or paste pictures on it, and copy it with a click.",
            "Profiles show what's in them: their pictures, the profiles inside, and their references and boards one click away.",
            "Drag anything from the sidebar onto the tabs to open it there.",
            "Name a project's orchestrator at the top of its page. It keeps its name from chat to chat, with its own rules and files.",
            "Agents can sort the skills on your PC, and a skill linked to a profile is named to every agent that loads it.",
        ],
    ),
    (
        "0.21.0",
        &[
            "Drag open ground to move a board again. Select is a tool in the bar at the foot (V), and Shift with a drag selects too.",
            "Ctrl+Z puts the sidebar back: moves, hiding, bookmarks and your categories.",
            "Showing hidden places has a Done button, and a click brings one back.",
            "A small icon tells a project from a profile or a board in the sidebar.",
            "The Spellbook takes pictures and tags, and agents can add words and look them up.",
            "A snip goes to your clipboard and nothing opens. Hold Shift to write about it, or turn on Write about a snip in Settings.",
        ],
    ),
    (
        "0.20.0",
        &[
            "Describe your references: open one and write what it is. You can also tap what you like about it, such as Shape or Light. Describe on the References tab takes you through them one by one.",
            "Agents now see every reference in a profile, with your own words first.",
            "Clips as references: drop a video of a minute or less on a profile. It plays when you open it, and agents read its frames with their times.",
            "Drop many pictures at once and add them as references.",
        ],
    ),
    (
        "0.19.0",
        &[
            "Boards: select everything with Ctrl+A, then line up, space out, lock, copy between boards, or copy it all as one picture. Text grows from its corner, and dragging open ground selects.",
            "A profile can have as many boards as you like, on its own Boards tab. References opens beside a board, to drag from or put on all at once.",
            "Edit on a picture opens it on your board Drawings, with the pen ready.",
            "Your own categories in the sidebar, each with a + to put things in.",
            "The Spellbook: words and terms that help you ask for things.",
            "Reminders at a day and a time, and Windows tells you.",
            "Drag pictures straight out into another app.",
            "Ctrl+K also finds settings and things to do.",
            "A copy of your vault every week, to a folder you pick.",
        ],
    ),
    (
        "0.18.0",
        &[
            "Pages open faster, and Inline takes less memory in the tray.",
            "Ctrl+Z undoes on every page, and Ctrl+F finds in the page you're on.",
            "Hide any place in the Library. History shows every change, with a way back.",
        ],
    ),
];

/// What's new in this version.
pub fn in_version(version: &str) -> Option<&'static [&'static str]> {
    WHATS_NEW
        .iter()
        .find(|(v, _)| *v == version)
        .map(|(_, l)| *l)
}
