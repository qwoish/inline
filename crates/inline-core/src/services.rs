//! The services Accounts knows: a name to recognise, its logo and its site.

/// A service an account can be at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Service {
    /// Its logo's file name in inline-ui's `assets/brands`.
    pub id: &'static str,
    pub name: &'static str,
    /// Where you sign in, without `https://`.
    pub site: &'static str,
    /// Other names people type, in lower case.
    also: &'static [&'static str],
}

const fn s(
    id: &'static str,
    name: &'static str,
    site: &'static str,
    also: &'static [&'static str],
) -> Service {
    Service {
        id,
        name,
        site,
        also,
    }
}

pub const SERVICES: &[Service] = &[
    s(
        "claude",
        "Claude",
        "claude.ai",
        &["claude code", "anthropic"],
    ),
    s(
        "openai",
        "ChatGPT",
        "chatgpt.com",
        &["openai", "chat gpt", "gpt", "codex"],
    ),
    s("deepseek", "DeepSeek", "chat.deepseek.com", &["deep seek"]),
    s(
        "openrouter",
        "OpenRouter",
        "openrouter.ai",
        &["open router"],
    ),
    s("cloudflare", "Cloudflare", "dash.cloudflare.com", &[]),
    s("discord", "Discord", "discord.com", &[]),
    s("x", "X", "x.com", &["twitter"]),
    s("github", "GitHub", "github.com", &["git hub"]),
    s("githubcopilot", "GitHub Copilot", "github.com/copilot", &[]),
    s("gitlab", "GitLab", "gitlab.com", &[]),
    s("bitbucket", "Bitbucket", "bitbucket.org", &[]),
    s(
        "googlegemini",
        "Gemini",
        "gemini.google.com",
        &["google gemini", "ai studio", "google ai studio"],
    ),
    s("google", "Google", "myaccount.google.com", &[]),
    s("gmail", "Gmail", "mail.google.com", &["google mail"]),
    s("googledrive", "Google Drive", "drive.google.com", &[]),
    s(
        "googlecloud",
        "Google Cloud",
        "console.cloud.google.com",
        &["gcp"],
    ),
    s("youtube", "YouTube", "youtube.com", &["yt"]),
    s("grok", "Grok", "grok.com", &[]),
    s("xai", "xAI", "x.ai", &[]),
    s("perplexity", "Perplexity", "perplexity.ai", &[]),
    s(
        "mistralai",
        "Mistral",
        "chat.mistral.ai",
        &["le chat", "mistral ai"],
    ),
    s(
        "copilot",
        "Copilot",
        "copilot.microsoft.com",
        &["microsoft copilot"],
    ),
    s("cursor", "Cursor", "cursor.com", &[]),
    s("windsurf", "Windsurf", "windsurf.com", &[]),
    s(
        "huggingface",
        "Hugging Face",
        "huggingface.co",
        &["huggingface"],
    ),
    s("groq", "Groq", "groq.com", &[]),
    s("replicate", "Replicate", "replicate.com", &[]),
    s("together", "Together AI", "together.ai", &[]),
    s("fireworks", "Fireworks AI", "fireworks.ai", &[]),
    s("cohere", "Cohere", "cohere.com", &[]),
    s("kimi", "Kimi", "kimi.com", &["moonshot"]),
    s("qwen", "Qwen", "chat.qwen.ai", &[]),
    s("manus", "Manus", "manus.im", &[]),
    s("poe", "Poe", "poe.com", &[]),
    s(
        "midjourney",
        "Midjourney",
        "midjourney.com",
        &["mid journey"],
    ),
    s("runway", "Runway", "runwayml.com", &["runwayml"]),
    s(
        "elevenlabs",
        "ElevenLabs",
        "elevenlabs.io",
        &["eleven labs"],
    ),
    s("suno", "Suno", "suno.com", &[]),
    s("ideogram", "Ideogram", "ideogram.ai", &[]),
    s("luma", "Luma", "lumalabs.ai", &[]),
    s("pika", "Pika", "pika.art", &[]),
    s("fal", "fal", "fal.ai", &["fal ai"]),
    s("lovable", "Lovable", "lovable.dev", &[]),
    s("v0", "v0", "v0.app", &[]),
    s("ollama", "Ollama", "ollama.com", &[]),
    s(
        "adobe",
        "Adobe",
        "account.adobe.com",
        &["photoshop", "creative cloud"],
    ),
    s("figma", "Figma", "figma.com", &[]),
    s("framer", "Framer", "framer.com", &[]),
    s("sketchfab", "Sketchfab", "sketchfab.com", &[]),
    s(
        "artstation",
        "ArtStation",
        "artstation.com",
        &["art station"],
    ),
    s("behance", "Behance", "behance.net", &[]),
    s("dribbble", "Dribbble", "dribbble.com", &[]),
    s("deviantart", "DeviantArt", "deviantart.com", &[]),
    s("blender", "Blender", "blender.org", &[]),
    s("houdini", "Houdini", "sidefx.com", &["sidefx"]),
    s("autodesk", "Autodesk", "autodesk.com", &[]),
    s("unity", "Unity", "unity.com", &[]),
    s(
        "unrealengine",
        "Unreal Engine",
        "unrealengine.com",
        &["unreal"],
    ),
    s("epicgames", "Epic Games", "epicgames.com", &["epic"]),
    s("notion", "Notion", "notion.so", &[]),
    s("obsidian", "Obsidian", "obsidian.md", &[]),
    s("linear", "Linear", "linear.app", &[]),
    s("trello", "Trello", "trello.com", &[]),
    s("atlassian", "Atlassian", "atlassian.com", &["confluence"]),
    s("jira", "Jira", "atlassian.com", &[]),
    s("zoom", "Zoom", "zoom.us", &[]),
    s("raycast", "Raycast", "raycast.com", &[]),
    s("jetbrains", "JetBrains", "jetbrains.com", &[]),
    s(
        "microsoft",
        "Microsoft",
        "account.microsoft.com",
        &["outlook", "hotmail", "windows", "office"],
    ),
    s("apple", "Apple", "account.apple.com", &["apple id"]),
    s("icloud", "iCloud", "icloud.com", &[]),
    s("aws", "AWS", "aws.amazon.com", &["amazon web services"]),
    s("vercel", "Vercel", "vercel.com", &[]),
    s("netlify", "Netlify", "netlify.com", &[]),
    s("supabase", "Supabase", "supabase.com", &[]),
    s("firebase", "Firebase", "firebase.google.com", &[]),
    s("railway", "Railway", "railway.com", &[]),
    s("render", "Render", "render.com", &[]),
    s(
        "digitalocean",
        "DigitalOcean",
        "digitalocean.com",
        &["digital ocean"],
    ),
    s("hetzner", "Hetzner", "hetzner.com", &[]),
    s("hostinger", "Hostinger", "hostinger.com", &[]),
    s("ovh", "OVH", "ovhcloud.com", &["ovhcloud"]),
    s("vultr", "Vultr", "vultr.com", &[]),
    s("flydotio", "Fly.io", "fly.io", &["fly"]),
    s("docker", "Docker", "docker.com", &["docker hub"]),
    s("mongodb", "MongoDB", "mongodb.com", &[]),
    s("postman", "Postman", "postman.com", &[]),
    s("sentry", "Sentry", "sentry.io", &[]),
    s("posthog", "PostHog", "posthog.com", &[]),
    s("resend", "Resend", "resend.com", &[]),
    s("cloudinary", "Cloudinary", "cloudinary.com", &[]),
    s("npm", "npm", "npmjs.com", &[]),
    s("pypi", "PyPI", "pypi.org", &[]),
    s("namecheap", "Namecheap", "namecheap.com", &[]),
    s("godaddy", "GoDaddy", "godaddy.com", &[]),
    s("porkbun", "Porkbun", "porkbun.com", &[]),
    s("stackoverflow", "Stack Overflow", "stackoverflow.com", &[]),
    s("reddit", "Reddit", "reddit.com", &[]),
    s("instagram", "Instagram", "instagram.com", &["insta"]),
    s("tiktok", "TikTok", "tiktok.com", &["tik tok"]),
    s("facebook", "Facebook", "facebook.com", &[]),
    s("threads", "Threads", "threads.com", &[]),
    s("snapchat", "Snapchat", "snapchat.com", &[]),
    s("pinterest", "Pinterest", "pinterest.com", &[]),
    s("bluesky", "Bluesky", "bsky.app", &[]),
    s("mastodon", "Mastodon", "joinmastodon.org", &[]),
    s("tumblr", "Tumblr", "tumblr.com", &[]),
    s("quora", "Quora", "quora.com", &[]),
    s("whatsapp", "WhatsApp", "web.whatsapp.com", &[]),
    s("telegram", "Telegram", "web.telegram.org", &[]),
    s("signal", "Signal", "signal.org", &[]),
    s("twitch", "Twitch", "twitch.tv", &[]),
    s("kick", "Kick", "kick.com", &[]),
    s("steam", "Steam", "store.steampowered.com", &[]),
    s("roblox", "Roblox", "roblox.com", &[]),
    s("playstation", "PlayStation", "playstation.com", &["psn"]),
    s("ea", "EA", "ea.com", &["electronic arts"]),
    s("ubisoft", "Ubisoft", "ubisoft.com", &[]),
    s("battledotnet", "Battle.net", "battle.net", &["blizzard"]),
    s("itchdotio", "itch.io", "itch.io", &["itch"]),
    s("gogdotcom", "GOG", "gog.com", &[]),
    s("curseforge", "CurseForge", "curseforge.com", &[]),
    s("modrinth", "Modrinth", "modrinth.com", &[]),
    s("netflix", "Netflix", "netflix.com", &[]),
    s("spotify", "Spotify", "open.spotify.com", &[]),
    s("applemusic", "Apple Music", "music.apple.com", &[]),
    s("tidal", "TIDAL", "tidal.com", &[]),
    s(
        "soundcloud",
        "SoundCloud",
        "soundcloud.com",
        &["sound cloud"],
    ),
    s("bandcamp", "Bandcamp", "bandcamp.com", &[]),
    s("crunchyroll", "Crunchyroll", "crunchyroll.com", &[]),
    s("hbomax", "HBO Max", "hbomax.com", &["hbo"]),
    s("imdb", "IMDb", "imdb.com", &[]),
    s("letterboxd", "Letterboxd", "letterboxd.com", &[]),
    s("patreon", "Patreon", "patreon.com", &[]),
    s("kofi", "Ko-fi", "ko-fi.com", &["kofi"]),
    s("gumroad", "Gumroad", "gumroad.com", &[]),
    s("substack", "Substack", "substack.com", &[]),
    s("medium", "Medium", "medium.com", &[]),
    s("shopify", "Shopify", "shopify.com", &[]),
    s("etsy", "Etsy", "etsy.com", &[]),
    s("ebay", "eBay", "ebay.com", &[]),
    s("paypal", "PayPal", "paypal.com", &["pay pal"]),
    s("stripe", "Stripe", "dashboard.stripe.com", &[]),
    s("wise", "Wise", "wise.com", &[]),
    s("revolut", "Revolut", "revolut.com", &[]),
    s("cashapp", "Cash App", "cash.app", &["cashapp"]),
    s("klarna", "Klarna", "klarna.com", &[]),
    s("coinbase", "Coinbase", "coinbase.com", &[]),
    s("binance", "Binance", "binance.com", &[]),
    s("airbnb", "Airbnb", "airbnb.com", &[]),
    s("uber", "Uber", "uber.com", &[]),
    s("duolingo", "Duolingo", "duolingo.com", &[]),
    s("strava", "Strava", "strava.com", &[]),
    s("wikipedia", "Wikipedia", "wikipedia.org", &[]),
    s("dropbox", "Dropbox", "dropbox.com", &[]),
    s(
        "proton",
        "Proton",
        "account.proton.me",
        &["protonmail", "proton mail", "proton vpn"],
    ),
    s("tuta", "Tuta", "app.tuta.com", &["tutanota"]),
    s("bitwarden", "Bitwarden", "vault.bitwarden.com", &[]),
    s("1password", "1Password", "1password.com", &[]),
    s("mullvad", "Mullvad", "mullvad.net", &[]),
    s("nordvpn", "NordVPN", "nordvpn.com", &[]),
    s("expressvpn", "ExpressVPN", "expressvpn.com", &[]),
    s("brave", "Brave", "brave.com", &[]),
    s("firefox", "Firefox", "accounts.firefox.com", &["mozilla"]),
];

impl Service {
    /// Whether these words are in the service's name for it, and how many letters that is.
    fn said_in(&self, words: &str) -> Option<(usize, usize)> {
        std::iter::once(plain(self.name))
            .chain(self.also.iter().map(|a| plain(a)))
            .filter_map(|n| {
                let at = format!(" {words} ").find(&format!(" {n} "))?;
                // One letter only counts as the first word: "X", not "Vitamin X".
                (n.len() > 1 || at == 0).then_some((at, n.len()))
            })
            .min_by_key(|(at, len)| (*at, std::cmp::Reverse(*len)))
    }
}

/// Lower case, with everything but letters and digits as single spaces.
fn plain(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The part of a web address that names the site: `claude.ai` of `https://claude.ai/new`.
pub fn host(site: &str) -> &str {
    let s = site.trim();
    let s = s.split_once("://").map_or(s, |(_, rest)| rest);
    let s = s.split(['/', '?', '#']).next().unwrap_or(s);
    s.strip_prefix("www.").unwrap_or(s)
}

/// The service an account is at, from what you called it ("Claude 2") or else its site.
pub fn service_of(name: &str, site: &str) -> Option<&'static Service> {
    let words = plain(name);
    SERVICES
        .iter()
        .filter_map(|s| Some((s.said_in(&words)?, s)))
        .min_by_key(|((at, len), _)| (*at, std::cmp::Reverse(*len)))
        .map(|(_, s)| s)
        .or_else(|| {
            let h = host(site).to_lowercase();
            SERVICES.iter().find(|s| !h.is_empty() && host(s.site) == h)
        })
}

/// The services someone typing this may mean, the likeliest first: names that begin with it, then
/// names with a word that does. A web address finds the service it belongs to.
pub fn services_like(text: &str, most: usize) -> Vec<&'static Service> {
    let words = plain(text);
    if words.is_empty() {
        return Vec::new();
    }
    if text.contains('.') {
        let h = host(text).to_lowercase();
        let at: Vec<_> = SERVICES.iter().filter(|s| host(s.site) == h).collect();
        if !at.is_empty() {
            return at.into_iter().take(most).collect();
        }
    }
    let mut found: Vec<(usize, &Service)> = SERVICES
        .iter()
        .filter_map(|s| {
            let names = || std::iter::once(plain(s.name)).chain(s.also.iter().map(|a| plain(a)));
            let rank = if names().any(|n| n == words) {
                0
            } else if plain(s.name).starts_with(&words) {
                1
            } else if names().any(|n| n.starts_with(&words)) {
                2
            } else if names().any(|n| format!(" {n}").contains(&format!(" {words}"))) {
                3
            } else {
                return None;
            };
            Some((rank, s))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().take(most).map(|(_, s)| s).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(name: &str, site: &str) -> Option<&'static str> {
        service_of(name, site).map(|s| s.id)
    }

    #[test]
    fn a_typed_name_finds_its_service() {
        for (name, want) in [
            ("Claude 1", "claude"),
            ("claude", "claude"),
            ("Work ChatGPT", "openai"),
            ("chat gpt 2", "openai"),
            ("Deep Seek", "deepseek"),
            ("X", "x"),
            ("Twitter (old)", "x"),
            ("GitHub Copilot", "githubcopilot"),
            ("Google Drive work", "googledrive"),
            ("Apple Music", "applemusic"),
            ("Fly.io", "flydotio"),
        ] {
            assert_eq!(id(name, ""), Some(want), "{name}");
        }
        assert_eq!(id("Vitamin X", ""), None);
        assert_eq!(id("Claudette's shop", ""), None);
        assert_eq!(id("Bank", ""), None);
        assert_eq!(id("", ""), None);
    }

    #[test]
    fn the_site_says_it_when_the_name_doesn_t() {
        assert_eq!(id("Audits", "https://www.claude.ai/new"), Some("claude"));
        assert_eq!(id("Audits", "openrouter.ai"), Some("openrouter"));
        assert_eq!(id("Audits", "example.com"), None);
        // The name is what you see, so it wins.
        assert_eq!(id("Discord", "claude.ai"), Some("discord"));
    }

    #[test]
    fn typing_finds_what_you_may_mean() {
        let ids = |t: &str| -> Vec<&str> { services_like(t, 5).iter().map(|s| s.id).collect() };
        assert_eq!(ids("disc"), ["discord"]);
        assert_eq!(ids("Clau")[0], "claude");
        assert_eq!(ids("twitter")[0], "x");
        assert_eq!(ids("x")[0], "x");
        assert_eq!(ids("google").first(), Some(&"google"));
        assert!(ids("drive").contains(&"googledrive"));
        assert_eq!(ids("https://claude.ai/new"), ["claude"]);
        assert!(ids("mybank.com").is_empty());
        assert!(ids("My bank").is_empty());
        assert!(ids(" ").is_empty());
        assert_eq!(services_like("s", 5).len(), 5);
    }

    #[test]
    fn every_service_is_there_once() {
        let mut ids: Vec<&str> = SERVICES.iter().map(|s| s.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), SERVICES.len());
        for s in SERVICES {
            assert_eq!(
                id(s.name, ""),
                Some(s.id),
                "{} is found by its own name",
                s.name
            );
        }
    }
}
