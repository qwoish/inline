//! What each version brought, for Settings › About and the line after an update. Newest
//! first; a version nobody would notice a change in has none.

/// A version, and what's new in it.
pub const WHATS_NEW: &[(&str, &[&str])] = &[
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
