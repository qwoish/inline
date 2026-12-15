//! View model built exclusively through `inline_core::Vault`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use inline_core::{
    Item, Level, Photo, PhotoKind, Profile, ProfileTextKind, Vault, estimate_tokens,
};

use crate::components::{
    CardEntry, ReviewActions, RuleLead, SwitcherEntry, count_word, sentence_case,
};
use crate::needs::{NeedItem, ProjectRow, build_needs, project_rows};
use crate::plugin_ui::{PluginUiSpec, sample_knock_plugin};
use crate::thumbs::ThumbCache;

#[derive(Debug, Clone)]
pub struct HomeModel {
    pub cards: Vec<CardEntry>,
    pub plugins: Vec<PluginUiSpec>,
    /// Needs you: requests, account mismatches, then rules waiting.
    pub needs: Vec<NeedItem>,
    pub saved: Vec<inline_core::Note>,
    pub projects: Vec<ProjectRow>,
    /// Project files Inline couldn't read, said under Projects.
    pub project_problems: Vec<String>,
}

/// One photo in a profile's gallery, ready to draw.
#[derive(Debug, Clone)]
pub struct PhotoEntry {
    /// Screenshot reference id (or reference id) — unique key per photo.
    pub id: String,
    /// Owning rule id (or reference id) — used for Open the rule, Move to… and Remove.
    pub item_id: String,
    pub kind: PhotoKind,
    pub user_said: Option<String>,
    pub text: String,
    pub detail: Option<String>,
    /// Full-resolution image path (for the photo panel and external viewer).
    pub image_path: PathBuf,
    /// Cached thumbnail path (or `image_path` until built) for the gallery grid.
    pub thumb_path: PathBuf,
    pub is_rule: bool,
    pub is_saved: bool,
}

impl PhotoEntry {
    fn from_core(p: Photo, thumbs: &ThumbCache) -> Self {
        let thumb_path = thumbs
            .lookup(&p.image_path)
            .unwrap_or_else(|| p.image_path.clone());
        Self {
            id: p.id,
            item_id: p.item_id,
            kind: p.kind,
            user_said: p.user_said,
            text: p.text,
            detail: p.detail,
            image_path: p.image_path,
            thumb_path,
            is_rule: p.is_rule,
            is_saved: p.is_saved,
        }
    }
}

/// Picks up to three existing photos for a profile's Home card collage: prefers one liked
/// photo in the large left slot with disliked photos on the right when both exist, else the
/// first three in gallery order.
fn pick_card_photos(photos: &[Photo], thumbs: &ThumbCache) -> Vec<PathBuf> {
    let existing: Vec<&Photo> = photos.iter().filter(|p| p.image_path.is_file()).collect();
    if existing.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<&Photo> = Vec::with_capacity(3);
    if let Some(liked) = existing.iter().find(|p| p.kind == PhotoKind::Liked) {
        picked.push(liked);
        for d in existing.iter().filter(|p| p.kind == PhotoKind::Disliked) {
            if picked.len() >= 3 {
                break;
            }
            picked.push(d);
        }
    }
    for p in &existing {
        if picked.len() >= 3 {
            break;
        }
        if !picked.iter().any(|x| x.id == p.id) {
            picked.push(p);
        }
    }
    picked
        .into_iter()
        .map(|p| {
            thumbs
                .get_or_build(&p.image_path)
                .unwrap_or_else(|| p.image_path.clone())
        })
        .collect()
}

impl HomeModel {
    pub fn load(
        vault: &Vault,
        thumbs: &ThumbCache,
        include_sample_plugins: bool,
        accepted_plugin_ids: &[String],
    ) -> Self {
        Self::load_with_data(vault, thumbs, include_sample_plugins, accepted_plugin_ids).0
    }

    /// Loads Home along with the loaded profiles and projects so callers (`MainWindow`)
    /// can reuse them for `PageModel`, `SearchSnapshot`, and activation account checks
    /// without re-reading the vault from disk.
    pub fn load_with_data(
        vault: &Vault,
        thumbs: &ThumbCache,
        include_sample_plugins: bool,
        accepted_plugin_ids: &[String],
    ) -> (Self, Vec<Profile>, Vec<inline_core::Project>) {
        let all_names = vault.profile_names().unwrap_or_default();
        let mut titles: HashMap<String, String> = HashMap::new();
        let mut loaded = Vec::with_capacity(all_names.len());
        for name in &all_names {
            if let Ok(p) = vault.load(name) {
                titles.insert(name.clone(), p.title());
                loaded.push(p);
            }
        }

        let mut plugins = Vec::new();
        if include_sample_plugins {
            plugins.push(sample_knock_plugin(accepted_plugin_ids));
        }

        let (projects, project_problems) = vault.projects();
        let (needs, saved) = build_needs(
            vault,
            &loaded,
            &projects,
            &crate::notes_model::local_today(),
        );
        let cards = loaded
            .iter()
            .map(|p| {
                let raw_photos = vault.profile_photos_with_saved(p, &saved);
                let photos = pick_card_photos(&raw_photos, thumbs);
                CardEntry {
                    name: p.name.clone(),
                    title: p.title(),
                    parent_prefix: parent_prefix(&p.name, &titles),
                    when: p.when(),
                    photos,
                }
            })
            .collect();
        let home = Self {
            cards,
            plugins,
            needs,
            saved,
            projects: project_rows(&projects),
            project_problems,
        };
        (home, loaded, projects)
    }

    /// Refreshes Home card photo collages when only notes/saved pictures changed.
    pub fn refresh_card_photos(
        &mut self,
        vault: &Vault,
        thumbs: &ThumbCache,
        profiles: &[Profile],
    ) {
        for card in &mut self.cards {
            if let Some(p) = profiles.iter().find(|p| p.name == card.name) {
                let raw = vault.profile_photos_with_saved(p, &self.saved);
                card.photos = pick_card_photos(&raw, thumbs);
            }
        }
    }
}

/// `UI / ` for `ui/roblox`: every ancestor's title, then a slash.
fn parent_prefix(name: &str, titles: &HashMap<String, String>) -> Option<String> {
    let (parent_path, _) = name.rsplit_once('/')?;
    let mut segs = Vec::new();
    let mut acc = String::new();
    for seg in parent_path.split('/') {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        segs.push(titles.get(&acc).cloned().unwrap_or_else(|| seg.to_string()));
    }
    Some(format!("{} / ", segs.join(" / ")))
}

/// Items waiting for review, as Review shows them: a rule's own screenshot is part of the
/// rule, not an item of its own.
pub(crate) fn review_items(profile: &Profile) -> Vec<&Item> {
    profile
        .items()
        .filter(|i| i.needs_review() && i.doc.get_str("rule").is_none())
        .collect()
}

/// "Three new rules from claude-code": counts in words, the agent named when there is one.
pub(crate) fn waiting_phrase(items: &[&Item]) -> String {
    let n = items.len();
    let all_rules = items.iter().all(|i| i.level().is_some());
    let noun = match (all_rules, n) {
        (true, 1) => "new rule",
        (true, _) => "new rules",
        (false, 1) => "new item",
        (false, _) => "new items",
    };
    let mut agents: Vec<String> = items
        .iter()
        .map(|i| display_author(i.doc.get_str("by")))
        .collect();
    agents.sort();
    agents.dedup();
    let from = match agents.as_slice() {
        [one] if one != "you" => one.clone(),
        _ => "agents".to_string(),
    };
    sentence_case(&format!("{} {noun} from {from}", count_word(n)))
}

#[derive(Debug, Clone)]
pub struct PageModel {
    pub profile_name: String,
    pub profile_path: PathBuf,
    /// `UI / ` for a child profile, shown muted before `title`.
    pub parent_prefix: Option<String>,
    pub title: String,
    pub when: String,
    /// "Three new rules from claude-code." when something waits for review.
    pub waiting: Option<String>,
    pub sections: Vec<SectionData>,
    /// Gallery photos (rule screenshots + standalone reference images + saved pictures) in display order.
    pub photos: Vec<PhotoEntry>,
    /// True when the profile has at least one workflow or reusable prompt.
    pub has_workflows: bool,
    pub switcher: Vec<SwitcherEntry>,
    pub rendered_text: String,
    pub tokens: usize,
    pub budget: Option<u64>,
    pub load_error: Option<String>,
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
        expected_text: String,
        expected_section: std::sync::Arc<str>,
        file_path: PathBuf,
    },
    /// A link to a child or top-level profile.
    ProfileLink { target: String },
}

#[derive(Debug, Clone)]
pub struct RowData {
    pub id: String,
    pub source: RowSource,
    pub lead: RuleLead,
    pub text: String,
    /// Raw editable text when `Edit` is invoked (e.g. full bullet for Skills, text for Rules).
    pub edit_text: String,
    pub screenshot: Option<PathBuf>,
    pub is_new: bool,
    pub is_proposed: bool,
    /// Who and when, as a sentence: "claude-code added this two hours ago, with a screenshot."
    pub who: String,
    /// The exact time, shown on hover over `who`.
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
    /// Builds only the profile switcher list by reading `profile.md` headers (no item files).
    pub fn switcher_only(vault: &Vault, current: &str) -> Vec<SwitcherEntry> {
        let all_names = vault.profile_names().unwrap_or_default();
        let mut switcher = Vec::with_capacity(all_names.len());
        for name in all_names {
            let title = vault.profile_title(&name);
            switcher.push(SwitcherEntry {
                is_current: name == current,
                depth: name.matches('/').count(),
                name,
                title,
            });
        }
        switcher
    }

    /// Loads a profile and switcher data from `vault`.
    #[cfg(test)]
    pub fn load(vault: &Vault, profile_name: &str) -> Self {
        Self::load_with_thumbs_and_saved(vault, profile_name, &ThumbCache::default(), None)
    }

    /// Builds a `PageModel` reusing already-loaded profiles and saved items.
    pub fn from_loaded_profiles(
        vault: &Vault,
        profile_name: &str,
        thumbs: &ThumbCache,
        profiles: &[Profile],
    ) -> Self {
        Self::from_loaded_profiles_with_saved(vault, profile_name, thumbs, profiles, None)
    }

    pub fn from_loaded_profiles_with_saved(
        vault: &Vault,
        profile_name: &str,
        thumbs: &ThumbCache,
        profiles: &[Profile],
        saved: Option<&[inline_core::Note]>,
    ) -> Self {
        let mut titles: HashMap<String, String> = HashMap::with_capacity(profiles.len());
        let mut switcher = Vec::with_capacity(profiles.len());
        for p in profiles {
            let title = p.title();
            titles.insert(p.name.clone(), title.clone());
            switcher.push(SwitcherEntry {
                name: p.name.clone(),
                title,
                depth: p.name.matches('/').count(),
                is_current: p.name == profile_name,
            });
        }
        if let Some(profile) = profiles.iter().find(|p| p.name == profile_name) {
            return Self::from_profile(vault, profile, thumbs, &titles, switcher, saved);
        }
        Self::load_with_thumbs_and_saved(vault, profile_name, thumbs, saved)
    }

    pub fn load_with_thumbs_and_saved(
        vault: &Vault,
        profile_name: &str,
        thumbs: &ThumbCache,
        saved: Option<&[inline_core::Note]>,
    ) -> Self {
        let all_names = vault.profile_names().unwrap_or_default();

        let mut titles: HashMap<String, String> = HashMap::with_capacity(all_names.len());
        let mut switcher = Vec::with_capacity(all_names.len());
        for name in &all_names {
            let title = vault.profile_title(name);
            titles.insert(name.clone(), title.clone());
            switcher.push(SwitcherEntry {
                name: name.clone(),
                title,
                depth: name.matches('/').count(),
                is_current: name == profile_name,
            });
        }
        let parent_prefix = parent_prefix(profile_name, &titles);

        let profile_path = vault
            .profile_file_path(profile_name)
            .unwrap_or_else(|_| vault.root().to_path_buf());

        let profile = match vault.load(profile_name) {
            Ok(p) => p,
            Err(e) => {
                return Self {
                    profile_name: profile_name.to_string(),
                    profile_path,
                    parent_prefix,
                    title: profile_name.to_string(),
                    when: String::new(),
                    waiting: None,
                    sections: Vec::new(),
                    photos: Vec::new(),
                    has_workflows: false,
                    switcher,
                    rendered_text: String::new(),
                    tokens: 0,
                    budget: None,
                    load_error: Some(e.to_string()),
                };
            }
        };

        Self::from_profile(vault, &profile, thumbs, &titles, switcher, saved)
    }

    fn from_profile(
        vault: &Vault,
        profile: &Profile,
        thumbs: &ThumbCache,
        titles: &HashMap<String, String>,
        switcher: Vec<SwitcherEntry>,
        saved: Option<&[inline_core::Note]>,
    ) -> Self {
        let now_secs = now_unix_secs();
        let parent_prefix = parent_prefix(&profile.name, titles);
        let profile_path = vault
            .profile_file_path(&profile.name)
            .unwrap_or_else(|_| vault.root().to_path_buf());
        let rendered_text = match saved {
            Some(saved) => vault
                .render_with_saved(profile, Some(saved))
                .unwrap_or_default(),
            None => vault.render(profile).unwrap_or_default(),
        };
        let tokens = estimate_tokens(&rendered_text);
        let budget = profile.budget();
        let ref_images = collect_reference_images(vault, profile);
        let sections = build_sections(vault, profile, &profile_path, &ref_images, now_secs);
        let raw_photos = match saved {
            Some(saved) => vault.profile_photos_with_saved(profile, saved),
            None => vault.profile_photos(profile),
        };
        let photos: Vec<PhotoEntry> = raw_photos
            .into_iter()
            .filter(|p| p.image_path.is_file())
            .map(|p| PhotoEntry::from_core(p, thumbs))
            .collect();
        let has_workflows = [ProfileTextKind::Workflow, ProfileTextKind::Prompt]
            .into_iter()
            .any(|kind| {
                vault
                    .profile_texts_with_problems(&profile.name, kind)
                    .map(|(items, _)| !items.is_empty())
                    .unwrap_or(false)
            });
        let waiting_items = review_items(profile);
        let waiting =
            (!waiting_items.is_empty()).then(|| format!("{}.", waiting_phrase(&waiting_items)));

        Self {
            profile_name: profile.name.clone(),
            profile_path,
            parent_prefix,
            title: profile.title(),
            when: profile.when(),
            waiting,
            sections,
            photos,
            has_workflows,
            switcher,
            rendered_text,
            tokens,
            budget,
            load_error: None,
        }
    }

    /// Rebuilds the current profile's Gallery photos and rendered agent text when saved pictures change.
    pub fn refresh_saved_photos(
        &mut self,
        vault: &Vault,
        thumbs: &ThumbCache,
        profile: &Profile,
        saved: &[inline_core::Note],
    ) {
        self.photos = vault
            .profile_photos_with_saved(profile, saved)
            .into_iter()
            .filter(|p| p.image_path.is_file())
            .map(|p| PhotoEntry::from_core(p, thumbs))
            .collect();
        self.rendered_text = vault
            .render_with_saved(profile, Some(saved))
            .unwrap_or_default();
        self.tokens = estimate_tokens(&self.rendered_text);
    }

    pub fn has_photos(&self) -> bool {
        !self.photos.is_empty()
    }

    /// Updates thumbnail paths on `self.photos` after background thumbnail building finishes.
    pub fn apply_thumbs(&mut self, built: &HashMap<PathBuf, PathBuf>) {
        for ph in &mut self.photos {
            if let Some(t) = built.get(&ph.image_path) {
                ph.thumb_path = t.clone();
            }
        }
    }

    /// Flat list of all rows on the page in display order, for keyboard navigation.
    pub fn flat_rows(&self) -> Vec<&RowData> {
        self.sections.iter().flat_map(|s| s.rows.iter()).collect()
    }

    /// How many rows wait for review.
    pub fn review_count(&self) -> usize {
        self.flat_rows().iter().filter(|r| r.needs_review()).count()
    }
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

/// What every bullet row of one profile shares.
struct BulletCtx<'a> {
    profile: &'a Profile,
    profile_path: &'a std::path::Path,
    who: &'a str,
}

/// A bullet row from `profile.md`.
fn bullet_row(
    ctx: &BulletCtx,
    section: (&str, &std::sync::Arc<str>),
    key: &str,
    index: usize,
    lead: RuleLead,
    text: String,
    edit_text: String,
) -> RowData {
    let BulletCtx {
        profile,
        profile_path,
        who,
    } = *ctx;
    RowData {
        id: format!("{}-{key}-{index}", profile.name),
        source: RowSource::ProfileBullet {
            profile: profile.name.clone(),
            section: section.0.to_string(),
            index,
            expected_text: edit_text.clone(),
            expected_section: section.1.clone(),
            file_path: profile_path.to_path_buf(),
        },
        lead,
        text,
        edit_text,
        screenshot: None,
        is_new: false,
        is_proposed: false,
        who: who.to_string(),
        exact_time: profile
            .doc
            .get_str("created")
            .and_then(|c| format_exact(&c)),
        user_said: None,
        why: None,
        link_target: None,
    }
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

    let find_body = |names: &[&str]| {
        body_sections
            .iter()
            .find(|(h, _)| names.iter().any(|n| h.eq_ignore_ascii_case(n)))
    };
    let profile_who = profile_who(profile, now_secs);
    let ctx = BulletCtx {
        profile,
        profile_path,
        who: &profile_who,
    };
    let plain_bullets = |section: &str, key: &str, content: &str| -> Vec<RowData> {
        let expected = std::sync::Arc::from(content);
        parse_bullets(content)
            .into_iter()
            .enumerate()
            .map(|(i, text)| {
                bullet_row(
                    &ctx,
                    (section, &expected),
                    key,
                    i,
                    RuleLead::None,
                    text.clone(),
                    text,
                )
            })
            .collect()
    };

    // 1. How to work
    if let Some((heading, content)) = find_body(&["How to work"]) {
        push_if_non_empty(
            &mut sections,
            "How to work",
            plain_bullets(heading, "how", content),
        );
    }

    // 2-5. Dislikes, Likes, Never, Always (exact Level::ORDER from inline-core)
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
    if let Some((heading, content)) = find_body(&["Skills"]) {
        let expected = std::sync::Arc::from(content.as_str());
        let rows = parse_bullets(content)
            .into_iter()
            .enumerate()
            .map(|(i, line)| {
                let (skill, rest) = split_skill_bullet(&line);
                let lead = if skill.is_empty() {
                    RuleLead::None
                } else {
                    RuleLead::Strong(skill)
                };
                bullet_row(&ctx, (heading, &expected), "skill", i, lead, rest, line)
            })
            .collect::<Vec<_>>();
        push_if_non_empty(&mut sections, "Skills", rows);
    }

    // 7. Ask me first
    if let Some((heading, content)) =
        find_body(&["Ask first", "Ask the user first", "Ask me first"])
    {
        push_if_non_empty(
            &mut sections,
            "Ask me first",
            plain_bullets(heading, "ask", content),
        );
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
            let rows = plain_bullets(heading, &format!("extra-{heading}"), content);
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
                lead: RuleLead::Profile(child.title()),
                edit_text: when.clone(),
                text: when,
                screenshot: None,
                is_new: false,
                is_proposed: false,
                who: String::new(),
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
    let shot_path = rule
        .doc
        .get_str("screenshot")
        .as_deref()
        .and_then(|id| ref_images.get(id))
        .cloned();
    let text = rule.text();
    RowData {
        id: rule.id.clone(),
        source: RowSource::Item {
            id: rule.id.clone(),
            file_path: vault.item_file_path(rule),
        },
        lead: RuleLead::None,
        edit_text: text.clone(),
        text,
        who: item_who(rule, shot_path.is_some(), now_secs),
        screenshot: shot_path,
        is_new: rule.is_new(),
        is_proposed: rule.is_proposed(),
        exact_time: rule.doc.get_str("created").and_then(|c| format_exact(&c)),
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
    let extra_body = (!body.is_empty() && body != summary).then_some(body);
    let img_path = ref_images.get(&item.id).cloned();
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
        lead: RuleLead::Strong(title),
        edit_text,
        text: summary,
        who: item_who(item, img_path.is_some(), now_secs),
        screenshot: img_path,
        is_new: item.is_new(),
        is_proposed: item.is_proposed(),
        exact_time: item.doc.get_str("created").and_then(|c| format_exact(&c)),
        user_said: None,
        why: extra_body,
        link_target: None,
    }
}

fn build_memory_row(vault: &Vault, item: &Item, now_secs: u64) -> RowData {
    let has_title = item.doc.get_str("title").is_some();
    let body = item.text();
    let title = item.title();
    let extra_body = (has_title && !body.is_empty() && body != title).then_some(body);
    RowData {
        id: item.id.clone(),
        source: RowSource::Item {
            id: item.id.clone(),
            file_path: vault.item_file_path(item),
        },
        lead: RuleLead::None,
        edit_text: title.clone(),
        text: title,
        who: item_who(item, false, now_secs),
        screenshot: None,
        is_new: item.is_new(),
        is_proposed: item.is_proposed(),
        exact_time: item.doc.get_str("created").and_then(|c| format_exact(&c)),
        user_said: None,
        why: extra_body,
        link_target: None,
    }
}

/// Formats author name for people: SEED.md items (`seed`) and app/user items read as `"you"`.
pub(crate) fn display_author(by: Option<String>) -> String {
    match by.as_deref().map(str::trim) {
        None | Some("") | Some("seed") | Some("app") | Some("user") | Some("you") => {
            "you".to_string()
        }
        Some(other) => other.to_string(),
    }
}

fn is_seed(by: Option<&str>) -> bool {
    by.map(str::trim) == Some("seed")
}

/// "claude-code added this two hours ago, with a screenshot."
fn item_who(item: &Item, has_shot: bool, now_secs: u64) -> String {
    let by_raw = item.doc.get_str("by");
    if is_seed(by_raw.as_deref()) && !item.needs_review() {
        return "From when you set Inline up.".to_string();
    }
    let by = display_author(by_raw);
    let verb = if item.is_proposed() {
        "suggested this"
    } else {
        "added this"
    };
    let mut s = if by == "you" {
        format!("You {verb}")
    } else {
        format!("{by} {verb}")
    };
    if let Some(age) = item
        .doc
        .get_str("created")
        .and_then(|c| format_age(&c, now_secs))
    {
        s.push(' ');
        s.push_str(&age);
    }
    if has_shot {
        s.push_str(", with a screenshot");
    }
    s.push('.');
    if item.is_external() {
        s.push_str(" It comes from an outside source.");
    }
    s
}

/// Who wrote a profile.md bullet.
fn profile_who(profile: &Profile, now_secs: u64) -> String {
    let by_raw = profile.doc.get_str("by");
    if by_raw.is_none() || is_seed(by_raw.as_deref()) {
        return "From when you set Inline up.".to_string();
    }
    let by = display_author(by_raw);
    let age = profile
        .doc
        .get_str("created")
        .and_then(|c| format_age(&c, now_secs))
        .map(|a| format!(" {a}"))
        .unwrap_or_default();
    if by == "you" {
        format!("You wrote this in profile.md{age}.")
    } else {
        format!("{by} wrote this in profile.md{age}.")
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

pub(crate) fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Age in words: `just now`, `five minutes ago`, `two hours ago`,
/// `yesterday`, `three days ago`, `two weeks ago`, `four months ago`.
pub fn format_age(rfc3339: &str, now_secs: u64) -> Option<String> {
    let ts = parse_rfc3339_secs(rfc3339)?;
    let diff = now_secs.saturating_sub(ts);
    let unit = |n: u64, one: &str, many: &str| {
        let word = count_word(n as usize);
        if n == 1 {
            format!("{word} {one} ago")
        } else {
            format!("{word} {many} ago")
        }
    };
    Some(if diff < 60 {
        "just now".to_string()
    } else if diff < 3600 {
        unit(diff / 60, "minute", "minutes")
    } else if diff < 86_400 {
        unit(diff / 3600, "hour", "hours")
    } else if diff < 2 * 86_400 {
        "yesterday".to_string()
    } else if diff < 14 * 86_400 {
        unit(diff / 86_400, "day", "days")
    } else if diff < 60 * 86_400 {
        unit(diff / (7 * 86_400), "week", "weeks")
    } else if diff < 365 * 86_400 {
        unit(diff / (30 * 86_400), "month", "months")
    } else {
        unit(diff / (365 * 86_400), "year", "years")
    })
}

/// The exact time for a tooltip: `10 Dec 2026, 19:02 UTC`.
pub fn format_exact(rfc3339: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let s = rfc3339.trim();
    parse_rfc3339_secs(s)?;
    let y = s.get(0..4)?;
    let m: usize = s.get(5..7)?.parse().ok()?;
    let d: u32 = s.get(8..10)?.parse().ok()?;
    let hm = s.get(11..16)?;
    Some(format!(
        "{d} {} {y}, {hm} UTC",
        MONTHS.get(m.checked_sub(1)?)?
    ))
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
        let age = |d: u64| format_age("2026-12-10T19:02:11Z", base + d);
        assert_eq!(age(20).as_deref(), Some("just now"));
        assert_eq!(age(300).as_deref(), Some("five minutes ago"));
        assert_eq!(age(3600).as_deref(), Some("one hour ago"));
        assert_eq!(age(2 * 3600).as_deref(), Some("two hours ago"));
        assert_eq!(age(30 * 3600).as_deref(), Some("yesterday"));
        assert_eq!(age(5 * 86_400).as_deref(), Some("five days ago"));
        assert_eq!(age(21 * 86_400).as_deref(), Some("three weeks ago"));
        assert_eq!(
            format_exact("2026-12-10T19:02:11Z").as_deref(),
            Some("10 Dec 2026, 19:02 UTC")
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
        // Seeded rules read as part of setting Inline up; agent rules name the agent.
        let seeded_dislike = &ui_page.sections[1].rows[0];
        assert_eq!(seeded_dislike.who, "From when you set Inline up.");
        let agent_rule = ui_page.sections[1]
            .rows
            .iter()
            .find(|r| r.is_new)
            .expect("agent rule");
        assert!(agent_rule.who.starts_with("claude-code added this"));

        assert_eq!(
            ui_page.waiting.as_deref(),
            Some("One new rule from claude-code.")
        );
        let tree: Vec<(&str, usize, bool)> = ui_page
            .switcher
            .iter()
            .map(|e| (e.name.as_str(), e.depth, e.is_current))
            .collect();
        assert_eq!(
            tree,
            vec![
                ("main", 0, false),
                ("me", 0, false),
                ("ui", 0, true),
                ("ui/roblox", 1, false)
            ]
        );
        let raw_profile = vault.load("ui").unwrap();
        assert_eq!(ui_page.rendered_text, vault.render(&raw_profile).unwrap());

        let child_page = PageModel::load(&vault, "ui/roblox");
        assert_eq!(
            child_page.waiting.as_deref(),
            Some("One new rule from claude-code.")
        );
        let proposed_row = child_page.flat_rows()[0];
        assert!(proposed_row.is_proposed);
        assert_eq!(
            proposed_row.review_actions(true),
            ReviewActions::ReviewProposed
        );

        let thumbs = ThumbCache::new(dir.path().join("thumbs"));
        let home_plain = HomeModel::load(&vault, &thumbs, false, &[]);
        assert!(home_plain.plugins.is_empty());
        assert_eq!(home_plain.cards.len(), 4);
        assert_eq!(home_plain.cards[0].name, "main");
        assert_eq!(home_plain.cards[3].parent_prefix.as_deref(), Some("UI / "));
        assert!(home_plain.cards[3].photos.is_empty());
        assert!(home_plain.cards[1].photos.len() <= 3);
        let needs: Vec<(&str, &str)> = home_plain
            .needs
            .iter()
            .map(|n| (n.key.as_str(), n.strip_sentence.as_str()))
            .collect();
        assert_eq!(
            needs,
            vec![
                ("rules:ui", "One new rule from claude-code in UI."),
                (
                    "rules:ui/roblox",
                    "One new rule from claude-code in Roblox UI."
                ),
            ]
        );
        assert!(home_plain.projects.is_empty());

        let home_with_sample = HomeModel::load(&vault, &thumbs, true, &[]);
        assert_eq!(home_with_sample.plugins.len(), 1);
        assert_eq!(home_with_sample.plugins[0].id, "knock");
        assert!(home_with_sample.plugins[0].is_sample);
        assert!(home_with_sample.plugins[0].tab.is_some());
        assert!(home_with_sample.plugins[0].home_line.contains("FIX-4"));
    }
}
