//! Search only what is safe to put on screen. In particular the original URL
//! never becomes part of the search corpus, even as a hidden keyword.
use apikit_core::store;
use std::borrow::Cow;

pub(super) struct Query {
    words: Vec<String>,
}

const MAX_WORDS: usize = 16;

impl Query {
    pub(super) fn new(input: &str) -> Self {
        let words = input
            .split_whitespace()
            .take(MAX_WORDS + 1)
            .map(str::to_lowercase)
            .collect();
        Self { words }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Require every word, allowing a method, folder and endpoint name to
    /// come from different fields. Preserve caller order on equal scores.
    pub(super) fn score(&self, title: &str, sub: &str, tags: &str) -> Option<i32> {
        if self.is_empty() {
            return Some(0);
        }
        // A pasted payload must not multiply work by its number of words.
        if self.words.len() > MAX_WORDS {
            return None;
        }
        let title = fold(title);
        let sub = fold(sub);
        let tags = fold(tags);
        let mut score = 0;
        for word in &self.words {
            score += if title == *word {
                100
            } else if title.starts_with(word) {
                80
            } else if title.contains(word) {
                60
            } else if sub.starts_with(word) {
                45
            } else if sub.contains(word) {
                35
            } else if tags.contains(word) {
                20
            } else {
                return None;
            };
        }
        Some(score)
    }
}

// Most project names and paths are already lowercase or have no case.
fn fold(text: &str) -> Cow<'_, str> {
    if text.chars().any(char::is_uppercase) {
        Cow::Owned(text.to_lowercase())
    } else {
        Cow::Borrowed(text)
    }
}

/// Keep the draft path without resolving variables or including the authority.
/// Stop at opaque data rather than guessing which part of a token is public.
pub(super) fn safe_path(url: &str) -> String {
    let end = url.floor_char_boundary(8192.min(url.len()));
    let head = url[..end].split(['?', '#']).next().unwrap_or_default();
    if head.len() == end && end < url.len() {
        return String::new();
    }
    let head = head.trim();
    if head.is_empty() || head.contains('\\') || head.chars().any(char::is_control) {
        return String::new();
    }
    let path = if let Some(authority) = head
        .strip_prefix("//")
        .or_else(|| head.split_once("://").map(|(_, rest)| rest))
    {
        authority
            .trim_start_matches('/')
            .split_once('/')
            .map_or("", |(_, p)| p)
    } else if let Some(var) = head.strip_prefix("{{") {
        var.split_once("}}").map_or("", |(_, p)| p)
    } else {
        head
    };

    let mut public = String::with_capacity(path.len().min(256) + 1);
    let mut mask_next = false;
    for part in path.split('/').filter(|p| !p.is_empty()) {
        public.push('/');
        if mask_next || opaque(part) || public.len() + part.len() > 512 {
            public.push('…');
            break;
        }
        public.push_str(part);
        mask_next = part.eq_ignore_ascii_case("key") || store::sensitive(part);
    }
    if public.is_empty() {
        public.push('/');
    }
    public
}

fn opaque(part: &str) -> bool {
    part.contains(['@', '=', ';', '%', '&'])
        || (part.len() >= 24 && part.is_ascii())
        || private_value(part)
}

pub(super) fn private_value(part: &str) -> bool {
    part.eq_ignore_ascii_case("bearer")
        || ["sk-", "ghp_", "github_pat_", "xoxb-", "eyJ", "Bearer "]
            .iter()
            .any(|p| {
                part.get(..p.len())
                    .is_some_and(|s| s.eq_ignore_ascii_case(p))
            })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_requires_all_words_and_prefers_title() {
        let q = Query::new("  pOsT\t库 存   /V1/ ");
        assert!(q.score("库存", "/v1/items", "POST").is_some());
        assert!(q.score("库存", "/v1/items", "GET").is_none());
        let q = Query::new("cAFÉ");
        let exact = q.score("Café", "", "");
        let prefix = q.score("CAFÉ 查询", "", "");
        let substring = q.score("打开 Café", "", "");
        assert!(exact > prefix && prefix > substring);
        assert!(substring > q.score("打开", "/café", ""));
        let q = Query::new("\t　 ");
        assert!(q.is_empty());
        assert_eq!(q.score("接口", "", ""), Some(0));
    }

    #[test]
    fn only_the_route_is_discoverable() {
        for address in [
            "https://private:private@example.org:8443/v1/库存?name=private#private",
            "//user:private@example.org/v1/库存#private",
            "{{baseUrl}}/v1/库存?private",
            "v1/库存",
            "/v1/库存",
        ] {
            let path = safe_path(address);
            assert_eq!(path, "/v1/库存");
            assert!(Query::new("private").score("接口", &path, "GET").is_none());
        }
        assert_eq!(safe_path("https://user:private@example.org?private"), "/");
        assert_eq!(safe_path(""), "");
    }

    #[test]
    fn opaque_route_values_and_malformed_drafts_are_not_searchable() {
        for address in [
            "/v1/access_token/private",
            "/v1/KEY//private",
            "/v1/to%6ben/private",
            "/v1/sk-private",
            "/v1/1234567890abcdef1234567890abcdef-private",
            "/v1/a;sid=private",
            "https://private:pass@example.org",
            "https://user:private\\@example.org/x",
            "user:private@example.org/path",
            "https://private\n:pass@example.org/x",
            "{{incomplete/private",
        ] {
            assert!(!safe_path(address).contains("private"));
        }
        assert!(safe_path(&"私密".repeat(4096)).is_empty());
        assert_eq!(safe_path(&format!("/v1?id={}", "私密".repeat(4096))), "/v1");
    }
}
