//! View model built exclusively through `inline_core::Vault`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use inline_core::{Item, Level, Profile, Vault, estimate_tokens};

use crate::components::{HomeNoticeData, HomeProfileEntry, ItemLead, ReviewActions, SwitcherEntry};
use crate::plugin_ui::{PluginUiSpec, sample_knock_plugin};

#[derive(Debug, Clone)]
pub struct HomeModel {
    pub profiles: Vec<HomeProfileEntry>,
    pub plugins: Vec<PluginUiSpec>,
    pub notice: Option<HomeNoticeData>,
}

impl HomeModel {
    pub fn load(
        vault: &Vault,
        include_sample_plugins: bool,
        accepted_plugin_ids: &[String],
    ) -> Self {
        let now_secs = now_unix_secs();
        let all_names = vault.profile_names().unwrap_or_default();
        let all_links = vault.links().unwrap_or_default();
        let mut titles: HashMap<String, String> = HashMap::new();
        let mut loaded = Vec::with_capacity(all_names.len());
        for name in &all_names {
            if let Ok(p) = vault.load(name) {
                titles.insert(name.clone(), p.title());
                loaded.push(p);
            }
        }

        let mut profiles = Vec::with_capacity(loaded.len());
        let mut notice: Option<HomeNoticeData> = None;

        for p in &loaded {
            let has_new = profile_has_reviewable(p);
            let prof_notice = build_notice(p, now_secs).map(|n| n.sentence);
            if notice.is_none() {
                notice = build_home_notice(p, now_secs);
            }
            let parent_label = p.name.rsplit_once('/').map(|(parent_path, _)| {
                let mut segs = Vec::new();
                let mut acc = String::new();
                for seg in parent_path.split('/') {
                    if !acc.is_empty() {
                        acc.push('/');
                    }
                    acc.push_str(seg);
                    segs.push(titles.get(&acc).cloned().unwrap_or_else(|| seg.to_string()));
                }
                format!("{} /", segs.join(" / "))
            });

            let mut linked_profiles: Vec<String> = Vec::new();
            for other in &loaded {
                if p.name == "main" {
                    if other.name != "main" && !other.name.contains('/') {
                        linked_profiles.push(other.title());
                    }
                } else {
                    let prefix = format!("{}/", p.name);
                    if let Some(rest) = other.name.strip_prefix(&prefix)
                        && !rest.contains('/')
                    {
                        linked_profiles.push(other.title());
                    }
                }
            }

            let mut linked_folders: Vec<String> = all_links
                .iter()
                .filter(|l| l.profiles.iter().any(|n| n == &p.name))
                .map(|l| short_folder_name(&l.folder))
                .collect();
            for locked in p.lock() {
                let short = short_folder_name(&locked);
                if !linked_folders.contains(&short) {
                    linked_folders.push(short);
                }
            }

            let links_line = if !linked_profiles.is_empty() && !linked_folders.is_empty() {
                Some(format!(
                    "{} · {}",
                    linked_profiles.join(", "),
                    linked_folders.join(", ")
                ))
            } else if !linked_profiles.is_empty() {
                Some(linked_profiles.join(", "))
            } else if !linked_folders.is_empty() {
                Some(linked_folders.join(", "))
            } else if p.name != "main" {
                Some(
                    parent_label
                        .as_deref()
                        .map(|s| s.trim_end_matches(" /").to_string())
                        .unwrap_or_else(|| "Main".to_string()),
                )
            } else {
                None
            };
            let links_label = if !linked_profiles.is_empty() || !linked_folders.is_empty() {
                "Links to"
            } else {
                "Under"
            };

            let sections_summary = summarize_profile_sections(p);
            let rendered = vault.render(p).unwrap_or_default();
            let tokens = estimate_tokens(&rendered);
            let budget = p.budget();
            let over_budget = budget.is_some_and(|b| tokens as u64 > b);
            let token_line = match budget {
                Some(b) => format!("{tokens} of {b} tokens"),
                None => format!("{tokens} tokens"),
            };

            profiles.push(HomeProfileEntry {
                name: p.name.clone(),
                parent_label,
                title: p.title(),
                when: p.when(),
                is_main: p.name == "main",
                has_new,
                links_label: links_label.to_string(),
                links_line,
                sections_summary,
                token_line,
                over_budget,
                notice_line: prof_notice,
            });
        }

        let mut plugins = Vec::new();
        if include_sample_plugins {
            plugins.push(sample_knock_plugin(accepted_plugin_ids));
        }

        Self {
            profiles,
            plugins,
            notice,
        }
    }
}

fn short_folder_name(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

fn summarize_profile_sections(profile: &Profile) -> String {
    let mut names: Vec<&'static str> = Vec::new();
    let body_sections = profile.sections();
    let has_body = |candidates: &[&str]| {
        body_sections.iter().any(|(h, c)| {
            candidates.iter().any(|n| h.eq_ignore_ascii_case(n)) && !c.trim().is_empty()
        })
    };
    if has_body(&["How to work"]) {
        names.push("How to work");
    }
    if profile
        .rules
        .iter()
        .any(|r| r.level() == Some(Level::Avoid))
    {
        names.push("Dislikes");
    }
    if profile
        .rules
        .iter()
        .any(|r| r.level() == Some(Level::Prefer))
    {
        names.push("Likes");
    }
    if profile
        .rules
        .iter()
        .any(|r| r.level() == Some(Level::Never))
    {
        names.push("Never");
    }
    if profile
        .rules
        .iter()
        .any(|r| r.level() == Some(Level::Always))
    {
        names.push("Always");
    }
    if has_body(&["Skills"]) {
        names.push("Skills");
    }
    if has_body(&["Ask first", "Ask the user first", "Ask me first"]) {
        names.push("Ask me first");
    }
    if !profile.references.is_empty() {
        names.push("References");
    }
    if !profile.memory.is_empty() {
        names.push("Memory");
    }
    names.join(" · ")
}

#[derive(Debug, Clone)]
pub struct PageModel {
    pub profile_name: String,
    pub profile_path: PathBuf,
    pub title: String,
    pub when: String,
    pub crumb_parents: String,
    pub crumb_current: String,
    pub notice: Option<NoticeData>,
    pub sections: Vec<SectionData>,
    pub switcher: Vec<SwitcherEntry>,
    pub rendered_text: String,
    pub tokens: usize,
    pub budget: Option<u64>,
    pub load_error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct NoticeData {
    pub sentence: String,
}

#[derive(Debug, Clone)]
pub struct SectionData {
    pub label: String,
    pub rows: Vec<RowData>,
}

/// Identifies what backing vault entity a row represents for edit/remove/move/external-editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RowSource {
    /// A rule, reference, or memory file identified by its ULID.
    Item { id: String, file_path: PathBuf },
    /// A bullet line in `profile.md` under `section` at 0-based `index`.
    ProfileBullet {
        profile: String,
        section: String,
        index: usize,
        file_path: PathBuf,
    },
    /// A link to a child or top-level profile.
    ProfileLink { target: String },
}

#[derive(Debug, Clone)]
pub struct RowData {
    pub id: String,
    pub source: RowSource,
    pub lead: ItemLead,
    pub text: String,
    /// Raw editable text when `Edit` is invoked (e.g. full bullet for Skills, text for Rules).
    pub edit_text: String,
    pub thumbnail: Option<PathBuf>,
    pub screenshot: Option<PathBuf>,
    pub is_new: bool,
    pub is_proposed: bool,
    pub details_line: String,
    pub exact_time: Option<String>,
    pub user_said: Option<String>,
    pub why: Option<String>,
    /// When `Some`, clicking or pressing Enter navigates to this profile name instead of opening.
    pub link_target: Option<String>,
}

impl RowData {
    pub fn review_actions(&self, review_mode: bool) -> ReviewActions {
        if review_mode && self.is_proposed {
            ReviewActions::ReviewProposed
        } else if review_mode && self.is_new {
            ReviewActions::ReviewNew
        } else {
            ReviewActions::Standard
        }
    }

    pub fn needs_review(&self) -> bool {
        self.is_new || self.is_proposed
    }

    pub fn can_move(&self) -> bool {
        matches!(self.source, RowSource::Item { .. })
    }

    pub fn file_path(&self) -> Option<&PathBuf> {
        match &self.source {
            RowSource::Item { file_path, .. } | RowSource::ProfileBullet { file_path, .. } => {
                Some(file_path)
            }
            RowSource::ProfileLink { .. } => None,
        }
    }
}

impl PageModel {
    /// Loads a profile and switcher data from `vault`.
    pub fn load(vault: &Vault, profile_name: &str) -> Self {
        let now_secs = now_unix_secs();
        let all_names = vault.profile_names().unwrap_or_default();

        let mut titles: HashMap<String, String> = HashMap::new();
        let mut switcher = Vec::with_capacity(all_names.len());
        for name in &all_names {
            if let Ok(p) = vault.load(name) {
                let title = p.title();
                let has_new = profile_has_reviewable(&p);
                titles.insert(name.clone(), title.clone());
                let depth = name.matches('/').count();
                switcher.push(SwitcherEntry {
                    name: name.clone(),
                    title,
                    depth,
                    is_current: name == profile_name,
                    has_new,
                });
            }
        }

        let profile_path = vault
            .profile_file_path(profile_name)
            .unwrap_or_else(|_| vault.root().to_path_buf());

        let profile = match vault.load(profile_name) {
            Ok(p) => p,
            Err(e) => {
                return Self {
                    profile_name: profile_name.to_string(),
                    profile_path,
                    title: profile_name.to_string(),
                    when: String::new(),
                    crumb_parents: String::new(),
                    crumb_current: profile_name.to_string(),
                    notice: None,
                    sections: Vec::new(),
                    switcher,
                    rendered_text: String::new(),
                    tokens: 0,
                    budget: None,
                    load_error: Some(e.to_string()),
                };
            }
        };

        let rendered_text = vault.render(&profile).unwrap_or_default();
        let tokens = estimate_tokens(&rendered_text);
        let budget = profile.budget();
        let (crumb_parents, crumb_current) = build_crumbs(&profile, &titles);

        let ref_images = collect_reference_images(vault, &profile);
        let sections = build_sections(vault, &profile, &profile_path, &ref_images, now_secs);
        let notice = build_notice(&profile, now_secs);

        Self {
            profile_name: profile.name.clone(),
            profile_path,
            title: profile.title(),
            when: profile.when(),
            crumb_parents,
            crumb_current,
            notice,
            sections,
            switcher,
            rendered_text,
            tokens,
            budget,
            load_error: None,
        }
    }

    /// Flat list of all rows on the page in display order, for keyboard navigation.
    pub fn flat_rows(&self) -> Vec<&RowData> {
        self.sections.iter().flat_map(|s| s.rows.iter()).collect()
    }
}

fn build_crumbs(profile: &Profile, titles: &HashMap<String, String>) -> (String, String) {
    let cur_title = profile.title();
    if profile.name == "main" {
        return (String::new(), cur_title);
    }
    let mut parents = vec![
        titles
            .get("main")
            .cloned()
            .unwrap_or_else(|| "Main".to_string()),
    ];
    let mut prefix = String::new();
    if let Some((parent_path, _)) = profile.name.rsplit_once('/') {
        for seg in parent_path.split('/') {
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(seg);
            if let Some(t) = titles.get(&prefix) {
                parents.push(t.clone());
            }
        }
    }
    (format!("{} / ", parents.join(" / ")), cur_title)
}

fn collect_reference_images(vault: &Vault, profile: &Profile) -> HashMap<String, PathBuf> {
    let mut out = HashMap::new();
    for r in &profile.references {
        if let Some(path) = resolve_item_image(vault, r) {
            out.insert(r.id.clone(), path);
        }
    }
    out
}

fn resolve_item_image(vault: &Vault, item: &Item) -> Option<PathBuf> {
    let file = item.doc.get_str("image")?;
    if file.contains(['/', '\\']) || file.contains("..") {
        return None;
    }
    let dir = item.rel.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
    let mut path = vault.root().to_path_buf();
    for seg in dir.split('/').filter(|s| !s.is_empty()) {
        path.push(seg);
    }
    path.push(file);
    path.is_file().then_some(path)
}

fn build_sections(
    vault: &Vault,
    profile: &Profile,
    profile_path: &std::path::Path,
    ref_images: &HashMap<String, PathBuf>,
    now_secs: u64,
) -> Vec<SectionData> {
    let mut sections: Vec<SectionData> = Vec::new();
    let body_sections = profile.sections();

    let find_body = |names: &[&str]| -> Option<&str> {
        body_sections
            .iter()
            .find(|(h, _)| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
            .map(|(_, c)| c.as_str())
    };
    let profile_meta = profile_body_details(profile, now_secs);

    // 1. How to work
    if let Some(content) = find_body(&["How to work"]) {
        let rows = parse_bullets(content)
            .into_iter()
            .enumerate()
            .map(|(i, text)| RowData {
                id: format!("{}-how-{i}", profile.name),
                source: RowSource::ProfileBullet {
                    profile: profile.name.clone(),
                    section: "How to work".into(),
                    index: i,
                    file_path: profile_path.to_path_buf(),
                },
                lead: ItemLead::None,
                edit_text: text.clone(),
                text,
                thumbnail: None,
                screenshot: None,
                is_new: false,
                is_proposed: false,
                details_line: profile_meta.clone(),
                exact_time: profile.doc.get_str("created"),
                user_said: None,
                why: None,
                link_target: None,
            })
            .collect::<Vec<_>>();
        push_if_non_empty(&mut sections, "How to work", rows);
    }

    // 2-5. Dislikes, Likes, Never, Always (exact Level::ORDER from inline-core and the design)
    for level in Level::ORDER {
        let rows: Vec<RowData> = profile
            .rules
            .iter()
            .filter(|r| r.level() == Some(level))
            .map(|r| build_rule_row(vault, r, ref_images, now_secs))
            .collect();
        push_if_non_empty(&mut sections, level.heading(), rows);
    }

    // 6. Skills
    if let Some(content) = find_body(&["Skills"]) {
        let rows = parse_bullets(content)
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let (skill, rest) = split_skill_bullet(&line);
                RowData {
                    id: format!("{}-skill-{i}", profile.name),
                    source: RowSource::ProfileBullet {
                        profile: profile.name.clone(),
                        section: "Skills".into(),
                        index: i,
                        file_path: profile_path.to_path_buf(),
                    },
                    lead: if skill.is_empty() {
                        ItemLead::None
                    } else {
                        ItemLead::Skill(skill)
                    },
                    edit_text: line,
                    text: rest,
                    thumbnail: None,
                    screenshot: None,
                    is_new: false,
                    is_proposed: false,
                    details_line: profile_meta.clone(),
                    exact_time: profile.doc.get_str("created"),
                    user_said: None,
                    why: None,
                    link_target: None,
                }
            })
            .collect::<Vec<_>>();
        push_if_non_empty(&mut sections, "Skills", rows);
    }

    // 7. Ask me first
    if let Some(content) = find_body(&["Ask first", "Ask the user first", "Ask me first"]) {
        let rows = parse_bullets(content)
            .into_iter()
            .enumerate()
            .map(|(i, text)| RowData {
                id: format!("{}-ask-{i}", profile.name),
                source: RowSource::ProfileBullet {
                    profile: profile.name.clone(),
                    section: "Ask me first".into(),
                    index: i,
                    file_path: profile_path.to_path_buf(),
                },
                lead: ItemLead::None,
                edit_text: text.clone(),
                text,
                thumbnail: None,
                screenshot: None,
                is_new: false,
                is_proposed: false,
                details_line: profile_meta.clone(),
                exact_time: profile.doc.get_str("created"),
                user_said: None,
                why: None,
                link_target: None,
            })
            .collect::<Vec<_>>();
        push_if_non_empty(&mut sections, "Ask me first", rows);
    }

    // Extra custom sections in profile.md
    let known = [
        "How to work",
        "Skills",
        "Ask first",
        "Ask the user first",
        "Ask me first",
    ];
    for (heading, content) in &body_sections {
        if !heading.is_empty() && !known.iter().any(|k| heading.eq_ignore_ascii_case(k)) {
            let rows = parse_bullets(content)
                .into_iter()
                .enumerate()
                .map(|(i, text)| RowData {
                    id: format!("{}-extra-{heading}-{i}", profile.name),
                    source: RowSource::ProfileBullet {
                        profile: profile.name.clone(),
                        section: heading.clone(),
                        index: i,
                        file_path: profile_path.to_path_buf(),
                    },
                    lead: ItemLead::None,
                    edit_text: text.clone(),
                    text,
                    thumbnail: None,
                    screenshot: None,
                    is_new: false,
                    is_proposed: false,
                    details_line: profile_meta.clone(),
                    exact_time: profile.doc.get_str("created"),
                    user_said: None,
                    why: None,
                    link_target: None,
                })
                .collect::<Vec<_>>();
            push_if_non_empty(&mut sections, heading, rows);
        }
    }

    // 8. References (excluding rule-attached screenshots, matching render.rs)
    let ref_rows: Vec<RowData> = profile
        .references
        .iter()
        .filter(|r| r.doc.get_str("rule").is_none())
        .map(|r| build_reference_row(vault, r, ref_images, now_secs))
        .collect();
    push_if_non_empty(&mut sections, "References", ref_rows);

    // 9. Memory
    let mem_rows: Vec<RowData> = profile
        .memory
        .iter()
        .map(|m| build_memory_row(vault, m, now_secs))
        .collect();
    push_if_non_empty(&mut sections, "Memory", mem_rows);

    // 10. Profiles (Main) / Related profiles (non-Main)
    let child_names: Vec<String> = if profile.name == "main" {
        vault
            .profile_names()
            .unwrap_or_default()
            .into_iter()
            .filter(|n| n != "main" && !n.contains('/'))
            .collect()
    } else {
        profile.children.clone()
    };
    let mut link_rows = Vec::new();
    for child_name in child_names {
        if let Ok(child) = vault.load(&child_name) {
            let when = child.when();
            link_rows.push(RowData {
                id: format!("link-{child_name}"),
                source: RowSource::ProfileLink {
                    target: child_name.clone(),
                },
                lead: ItemLead::ProfileLink(child.title()),
                edit_text: when.clone(),
                text: when,
                thumbnail: None,
                screenshot: None,
                is_new: false,
                is_proposed: false,
                details_line: String::new(),
                exact_time: None,
                user_said: None,
                why: None,
                link_target: Some(child_name),
            });
        }
    }
    let dir_label = if profile.name == "main" {
        "Profiles"
    } else {
        "Related profiles"
    };
    push_if_non_empty(&mut sections, dir_label, link_rows);

    sections
}

fn push_if_non_empty(sections: &mut Vec<SectionData>, label: &str, rows: Vec<RowData>) {
    if !rows.is_empty() {
        sections.push(SectionData {
            label: label.to_string(),
            rows,
        });
    }
}

fn build_rule_row(
    vault: &Vault,
    rule: &Item,
    ref_images: &HashMap<String, PathBuf>,
    now_secs: u64,
) -> RowData {
    let shot_id = rule.doc.get_str("screenshot");
    let shot_path = shot_id
        .as_deref()
        .and_then(|id| ref_images.get(id))
        .cloned();
    let has_shot = shot_id.is_some();
    let is_proposed = rule.is_proposed();
    let is_new = rule.is_new();
    let text = rule.text();

    let details_line = format_item_details(rule, has_shot, is_proposed, now_secs);
    RowData {
        id: rule.id.clone(),
        source: RowSource::Item {
            id: rule.id.clone(),
            file_path: vault.item_file_path(rule),
        },
        lead: ItemLead::None,
        edit_text: text.clone(),
        text,
        thumbnail: shot_path.clone(),
        screenshot: shot_path,
        is_new,
        is_proposed,
        details_line,
        exact_time: rule.doc.get_str("created"),
        user_said: rule.doc.get_str("user_said"),
        why: rule.doc.get_str("why"),
        link_target: None,
    }
}

fn build_reference_row(
    vault: &Vault,
    item: &Item,
    ref_images: &HashMap<String, PathBuf>,
    now_secs: u64,
) -> RowData {
    let title = item.title();
    let summary = item.doc.get_str("summary").unwrap_or_default();
    let body = item.text();
    let extra_body = if !body.is_empty() && body != summary {
        Some(body)
    } else {
        None
    };
    let img_path = ref_images.get(&item.id).cloned();
    let has_img = img_path.is_some();
    let is_proposed = item.is_proposed();
    let is_new = item.is_new();
    let details_line = format_item_details(item, has_img, is_proposed, now_secs);
    let edit_text = if summary.is_empty() {
        title.clone()
    } else {
        summary.clone()
    };

    RowData {
        id: item.id.clone(),
        source: RowSource::Item {
            id: item.id.clone(),
            file_path: vault.item_file_path(item),
        },
        lead: ItemLead::Reference(title),
        edit_text,
        text: summary,
        thumbnail: img_path.clone(),
        screenshot: img_path,
        is_new,
        is_proposed,
        details_line,
        exact_time: item.doc.get_str("created"),
        user_said: None,
        why: extra_body,
        link_target: None,
    }
}

fn build_memory_row(vault: &Vault, item: &Item, now_secs: u64) -> RowData {
    let has_title = item.doc.get_str("title").is_some();
    let body = item.text();
    let title = item.title();
    let extra_body = if has_title && !body.is_empty() && body != title {
        Some(body)
    } else {
        None
    };
    let is_proposed = item.is_proposed();
    let is_new = item.is_new();
    let details_line = format_item_details(item, false, is_proposed, now_secs);

    RowData {
        id: item.id.clone(),
        source: RowSource::Item {
            id: item.id.clone(),
            file_path: vault.item_file_path(item),
        },
        lead: ItemLead::None,
        edit_text: title.clone(),
        text: title,
        thumbnail: None,
        screenshot: None,
        is_new,
        is_proposed,
        details_line,
        exact_time: item.doc.get_str("created"),
        user_said: None,
        why: extra_body,
        link_target: None,
    }
}

/// Formats author name for people: SEED.md items (`seed`) and app/user items read as `"you"`.
fn display_author(by: Option<String>) -> String {
    match by.as_deref().map(str::trim) {
        None | Some("") | Some("seed") | Some("app") | Some("user") | Some("you") => {
            "you".to_string()
        }
        Some(other) => other.to_string(),
    }
}

fn profile_body_details(profile: &Profile, now_secs: u64) -> String {
    let mut parts = Vec::new();
    let by = display_author(profile.doc.get_str("by"));
    parts.push(format!("Added by {by}"));
    if let Some(created) = profile.doc.get_str("created")
        && let Some(age) = format_age(&created, now_secs)
    {
        parts.push(age);
    }
    parts.push("profile.md".to_string());
    parts.join(" · ")
}

fn format_item_details(item: &Item, has_shot: bool, is_proposed: bool, now_secs: u64) -> String {
    let by = display_author(item.doc.get_str("by"));
    let verb = if is_proposed {
        "Suggested by"
    } else {
        "Added by"
    };
    let mut parts = vec![format!("{verb} {by}")];
    if let Some(created) = item.doc.get_str("created")
        && let Some(age) = format_age(&created, now_secs)
    {
        parts.push(age);
    }
    if has_shot {
        parts.push("screenshot attached".to_string());
    }
    if item.is_external() {
        parts.push("external source".to_string());
    }
    parts.join(" · ")
}

fn profile_has_reviewable(profile: &Profile) -> bool {
    profile.items().any(Item::needs_review)
}

/// Builds at most one notice line per page.
fn build_notice(profile: &Profile, now_secs: u64) -> Option<NoticeData> {
    let proposed: Vec<&Item> = profile.rules.iter().filter(|r| r.is_proposed()).collect();
    let new_items: Vec<&Item> = profile.rules.iter().filter(|r| r.is_new()).collect();

    if !new_items.is_empty() {
        let latest = new_items.last()?;
        let agent = display_author(latest.doc.get_str("by"));
        let n = new_items.len();
        let kind_word = uniform_level_noun(&new_items, n);
        let age = latest
            .doc
            .get_str("created")
            .and_then(|c| format_age(&c, now_secs))
            .unwrap_or_else(|| "just now".into());
        return Some(NoticeData {
            sentence: format!("{agent} added {n} {kind_word} {age}."),
        });
    }

    if !proposed.is_empty() {
        let latest = proposed.last()?;
        let agent = display_author(latest.doc.get_str("by"));
        let n = proposed.len();
        let word = if n == 1 { "rule" } else { "rules" };
        return Some(NoticeData {
            sentence: format!("{agent} suggests {n} {word}."),
        });
    }

    None
}

fn build_home_notice(profile: &Profile, now_secs: u64) -> Option<HomeNoticeData> {
    let proposed: Vec<&Item> = profile.rules.iter().filter(|r| r.is_proposed()).collect();
    let new_items: Vec<&Item> = profile.rules.iter().filter(|r| r.is_new()).collect();
    let title = profile.title();

    if !new_items.is_empty() {
        let latest = new_items.last()?;
        let agent = display_author(latest.doc.get_str("by"));
        let n = new_items.len();
        let kind_word = uniform_level_noun(&new_items, n);
        let age = latest
            .doc
            .get_str("created")
            .and_then(|c| format_age(&c, now_secs))
            .unwrap_or_else(|| "just now".into());
        return Some(HomeNoticeData {
            profile_name: profile.name.clone(),
            sentence: format!("{agent} added {n} {kind_word} in {title} {age}."),
        });
    }

    if !proposed.is_empty() {
        let latest = proposed.last()?;
        let agent = display_author(latest.doc.get_str("by"));
        let n = proposed.len();
        let word = if n == 1 { "rule" } else { "rules" };
        return Some(HomeNoticeData {
            profile_name: profile.name.clone(),
            sentence: format!("{agent} suggests {n} {word} in {title}."),
        });
    }

    None
}

fn uniform_level_noun(items: &[&Item], count: usize) -> &'static str {
    let first = items.first().and_then(|i| i.level());
    let all_same = first.is_some() && items.iter().all(|i| i.level() == first);
    if all_same {
        match (first, count) {
            (Some(Level::Avoid), 1) => "dislike",
            (Some(Level::Avoid), _) => "dislikes",
            (Some(Level::Prefer), 1) => "like",
            (Some(Level::Prefer), _) => "likes",
            (Some(Level::Never), 1) => "never rule",
            (Some(Level::Never), _) => "never rules",
            (Some(Level::Always), 1) => "always rule",
            (Some(Level::Always), _) => "always rules",
            _ => "rules",
        }
    } else if count == 1 {
        "rule"
    } else {
        "rules"
    }
}

/// Suggests a profile name from the foreground app and capture text.
pub fn suggest_profile(
    profiles: &[SwitcherEntry],
    foreground_app: Option<&str>,
    text: &str,
    has_image: bool,
) -> String {
    let hay = format!(
        "{} {}",
        foreground_app.unwrap_or_default().to_ascii_lowercase(),
        text.to_ascii_lowercase()
    );
    // Prefer specific non-main profiles whose name appears in text or app stem.
    for entry in profiles.iter().filter(|e| e.name != "main") {
        let leaf = entry.name.rsplit('/').next().unwrap_or(&entry.name);
        if hay.contains(&entry.name) || (leaf.len() >= 3 && hay.contains(leaf)) {
            return entry.name.clone();
        }
    }
    // Screenshots or visual terms default to `ui` when present.
    let ui_words = [
        "pill", "font", "button", "colour", "color", "layout", "padding", "margin", "border",
        "mock", "css", "theme", "dark", "light", "icon",
    ];
    if (has_image || ui_words.iter().any(|w| hay.contains(w)))
        && profiles.iter().any(|e| e.name == "ui")
    {
        return "ui".to_string();
    }
    profiles
        .first()
        .map(|e| e.name.clone())
        .unwrap_or_else(|| "main".to_string())
}

fn parse_bullets(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let text = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .unwrap_or(trimmed)
            .trim();
        if !text.is_empty() {
            out.push(text.to_string());
        }
    }
    out
}

fn split_skill_bullet(line: &str) -> (String, String) {
    let trimmed = line.trim();
    if let Some(rest) = trimmed.strip_prefix('`')
        && let Some((name, after)) = rest.split_once('`')
    {
        return (name.trim().to_string(), after.trim().to_string());
    }
    match trimmed.split_once(char::is_whitespace) {
        Some((first, rest)) => (first.trim().to_string(), rest.trim().to_string()),
        None => (trimmed.to_string(), String::new()),
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Natural age formatting: `just now`, `5m ago`, `4h ago`, `2d ago`, `3w ago`.
pub fn format_age(rfc3339: &str, now_secs: u64) -> Option<String> {
    let ts = parse_rfc3339_secs(rfc3339)?;
    let diff = now_secs.saturating_sub(ts);
    Some(if diff < 60 {
        "just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86_400 {
        format!("{}h ago", diff / 3600)
    } else if diff < 14 * 86_400 {
        format!("{}d ago", diff / 86_400)
    } else {
        format!("{}w ago", diff / (7 * 86_400))
    })
}

/// Parses UTC RFC 3339 timestamps (`YYYY-MM-DDTHH:MM:SSZ`) into Unix seconds.
pub fn parse_rfc3339_secs(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.len() < 20 {
        return None;
    }
    let y: i64 = s.get(0..4)?.parse().ok()?;
    let m: u32 = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let hh: u64 = s.get(11..13)?.parse().ok()?;
    let mm: u64 = s.get(14..16)?.parse().ok()?;
    let ss: u64 = s.get(17..19)?.parse().ok()?;
    let days = days_from_civil(y, m, d);
    if days < 0 {
        return None;
    }
    Some((days as u64) * 86_400 + hh * 3600 + mm * 60 + ss)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = (y - era * 400) as u64;
    let m = m as u64;
    let d = d as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + (doe as i64) - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3339_and_formats_ages() {
        assert_eq!(parse_rfc3339_secs("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_secs("2026-12-10T19:02:11Z"),
            Some(1_796_929_331)
        );
        let base = 1_796_929_331;
        assert_eq!(
            format_age("2026-12-10T19:02:11Z", base + 20).as_deref(),
            Some("just now")
        );
        assert_eq!(
            format_age("2026-12-10T19:02:11Z", base + 300).as_deref(),
            Some("5m ago")
        );
        assert_eq!(
            format_age("2026-12-10T19:02:11Z", base + 4 * 3600).as_deref(),
            Some("4h ago")
        );
        assert_eq!(
            format_age("2026-12-10T19:02:11Z", base + 5 * 86_400).as_deref(),
            Some("5d ago")
        );
        assert_eq!(
            format_age("2026-12-10T19:02:11Z", base + 21 * 86_400).as_deref(),
            Some("3w ago")
        );
    }

    #[test]
    fn seed_author_renders_as_you() {
        assert_eq!(display_author(Some("seed".into())), "you");
        assert_eq!(display_author(Some("app".into())), "you");
        assert_eq!(display_author(None), "you");
        assert_eq!(display_author(Some("claude-code".into())), "claude-code");
    }

    #[test]
    fn splits_skill_bullets() {
        assert_eq!(
            split_skill_bullet("`frontend-design` for every mockup"),
            ("frontend-design".into(), "for every mockup".into())
        );
        assert_eq!(
            split_skill_bullet("impeccable for UI critique, simplifying and polish passes"),
            (
                "impeccable".into(),
                "for UI critique, simplifying and polish passes".into()
            )
        );
    }

    #[test]
    fn loads_sections_in_design_order_with_nested_profiles_and_notices() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Vault::open(dir.path()).unwrap().with_agent("claude-code");
        vault
            .new_profile("ui/roblox", "Roblox UI guidelines.", Some("Roblox UI"), &[])
            .unwrap();
        vault
            .add_rule(inline_core::AddRule {
                profile: "ui".into(),
                level: Level::Avoid,
                text: "Cluttered toolbars.".into(),
                why: Some("Too noisy.".into()),
                user_said: Some("too cluttered".into()),
                screenshot: None,
            })
            .unwrap();
        vault
            .add_rule(inline_core::AddRule {
                profile: "ui/roblox".into(),
                level: Level::Never,
                text: "Use Offset for top-level layout.".into(),
                why: None,
                user_said: None,
                screenshot: None,
            })
            .unwrap();

        let ui_page = PageModel::load(&vault, "ui");
        let labels: Vec<&str> = ui_page.sections.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(
            labels,
            vec![
                "How to work",
                "Dislikes",
                "Likes",
                "Never",
                "Ask me first",
                "References",
                "Related profiles",
            ]
        );
        // Seeded rule displays "Added by you", never "Added by seed".
        let seeded_dislike = &ui_page.sections[1].rows[0];
        assert!(seeded_dislike.details_line.starts_with("Added by you"));

        let notice = ui_page.notice.as_ref().expect("notice line");
        assert!(notice.sentence.contains("claude-code added 1 dislike"));
        let tree: Vec<(&str, usize, bool)> = ui_page
            .switcher
            .iter()
            .map(|e| (e.name.as_str(), e.depth, e.has_new))
            .collect();
        assert_eq!(
            tree,
            vec![("main", 0, false), ("ui", 0, true), ("ui/roblox", 1, true)]
        );
        let raw_profile = vault.load("ui").unwrap();
        assert_eq!(ui_page.rendered_text, vault.render(&raw_profile).unwrap());

        let child_page = PageModel::load(&vault, "ui/roblox");
        let child_notice = child_page.notice.as_ref().expect("proposed notice");
        assert_eq!(child_notice.sentence, "claude-code suggests 1 rule.");
        let proposed_row = child_page.flat_rows()[0];
        assert!(proposed_row.is_proposed);
        assert_eq!(
            proposed_row.review_actions(true),
            ReviewActions::ReviewProposed
        );

        let home_plain = HomeModel::load(&vault, false, &[]);
        assert!(home_plain.plugins.is_empty());
        assert_eq!(home_plain.profiles.len(), 3);
        assert!(home_plain.profiles[0].is_main);
        assert_eq!(home_plain.profiles[0].links_line.as_deref(), Some("UI"));
        assert_eq!(home_plain.profiles[2].parent_label.as_deref(), Some("UI /"));
        let home_notice = home_plain.notice.as_ref().expect("cross-vault notice");
        assert_eq!(home_notice.profile_name, "ui");
        assert!(home_notice.sentence.contains("in UI"));

        let home_with_sample = HomeModel::load(&vault, true, &[]);
        assert_eq!(home_with_sample.plugins.len(), 1);
        assert_eq!(home_with_sample.plugins[0].id, "knock");
        assert!(home_with_sample.plugins[0].is_sample);
        assert!(home_with_sample.plugins[0].tab.is_some());
        assert!(home_with_sample.plugins[0].home_section.is_some());
    }
}
