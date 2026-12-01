use opencode_kit::client::Server;
use opencode_kit::model::parse_sessions;
use serde_json::Value;

use crate::chat::{Choice, Kind};

/// Root sessions on offer, as in Desktop's composer model.
pub const SESSIONS: usize = 5;
/// The server's default /api/fs/find limit.
pub const FILE_LIMIT: usize = 50;
/// How long a file query waits for the typing to stop, in seconds.
pub const FILE_DEBOUNCE: f64 = 0.100;
/// How long a file search waits for an answer before settling empty, in seconds.
pub const TIMEOUT: f64 = 10.0;

/// encodeURIComponent for a query value (opencode-kit keeps its own copy private).
pub fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }).collect()
}

fn list(v: &Value) -> &[Value] {
    let v = if v.is_array() { v } else { &v["data"] };
    v.as_array().map(|a| a.as_slice()).unwrap_or(&[])
}

fn field<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter().find_map(|k| v[k].as_str()).filter(|s| !s.is_empty())
}

/// The hydrated, per-directory @ catalog: agents and skills from the server, root sessions
/// capped at five, project references and the active session's open files. One read per directory;
/// the host replaces the catalog when the directory or its stamp changes.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    pub directory: String,
    pub agents: Vec<Choice>,
    pub skills: Vec<Choice>,
    pub sessions: Vec<Choice>,
    pub references: Vec<Choice>,
    pub open: Vec<Choice>,
    pub files: Vec<Choice>,
}

impl Catalog {
    /// Builds the catalog from one read of each endpoint. Hidden or primary agents, hidden
    /// references and sessions above the cap are dropped here, not in the suggestion state.
    pub fn from_json(directory: &str, agents: &Value, skills: &Value, references: &Value, sessions: &Value, open: &[String]) -> Self {
        let mut agents: Vec<Choice> = list(agents).iter()
            .filter(|a| a["hidden"].as_bool() != Some(true) && a["mode"].as_str() != Some("primary"))
            .filter_map(|a| {
                let id = field(a, &["id", "name"])?;
                let label = field(a, &["name", "id"])?;
                Some(Choice { id: id.to_owned(), label: label.to_owned(), kind: Kind::Agent })
            })
            .collect();
        agents.sort_by(|a, b| a.label.cmp(&b.label));
        let mut skills: Vec<Choice> = list(skills).iter()
            .filter_map(|s| {
                let id = field(s, &["id", "name"])?;
                let label = field(s, &["name", "id"])?;
                Some(Choice { id: id.to_owned(), label: label.to_owned(), kind: Kind::Skill })
            })
            .collect();
        skills.sort_by(|a, b| a.label.cmp(&b.label));
        let references: Vec<Choice> = list(references).iter()
            .filter(|r| r["hidden"].as_bool() != Some(true))
            .filter_map(|r| {
                let name = field(r, &["name"])?;
                let path = field(r, &["path"])?;
                Some(Choice { id: path.to_owned(), label: name.to_owned(), kind: Kind::Reference })
            })
            .collect();
        let mut found: Vec<_> = parse_sessions(sessions).into_iter().filter(|s| s.parent.is_none() && s.archived.is_none()).collect();
        found.sort_by(|a, b| b.active_ms().cmp(&a.active_ms()).then_with(|| a.id.cmp(&b.id)));
        let sessions = found.into_iter().take(SESSIONS).map(|s| Choice {
            id: s.id,
            label: if s.title.trim().is_empty() { "Untitled session".into() } else { s.title },
            kind: Kind::Session,
        }).collect();
        Catalog {
            directory: directory.to_owned(), agents, skills, sessions, references,
            open: open.iter().map(|p| Choice { id: p.clone(), label: p.clone(), kind: Kind::File }).collect(),
            files: Vec::new(),
        }
    }

    /// Reads each endpoint once for directory. A failed read leaves that kind empty; the host
    /// retries by asking for a fresh catalog rather than hammering the server per keystroke.
    pub fn hydrate(server: &Server, directory: &str, open: &[String]) -> Self {
        let at = format!("location%5Bdirectory%5D={}", percent_encode(directory));
        let read = |path: String| server.read(&path).ok();
        let agents = read(format!("/api/agent?{at}")).unwrap_or_default();
        let skills = read(format!("/api/skill?{at}")).unwrap_or_default();
        let references = read(format!("/api/reference?{at}")).unwrap_or_default();
        let sessions = read(format!("/api/session?parentID=null&archived=false&limit=100")).unwrap_or_default();
        Self::from_json(directory, &agents, &skills, &references, &sessions, open)
    }

    /// The name a skill pill sends alongside its id.
    pub fn skill_name(&self, id: &str) -> String {
        self.skills.iter().find(|s| s.id == id).map_or_else(|| id.to_owned(), |s| s.label.clone())
    }

    /// The rows for a query, in fuzzysort order within each group: skills, agents, sessions,
    /// references, open files, then server-found files. The last two groups are kept apart even
    /// though both are Kind::File.
    pub fn rows(&self, needle: &str) -> Vec<Choice> {
        let mut items: Vec<(Choice, u8)> = Vec::new();
        let pair = |c: Choice| { let g = c.kind.group(); (c, g) };
        items.extend(self.references.iter().cloned().map(pair));
        items.extend(self.skills.iter().cloned().map(pair));
        items.extend(self.agents.iter().cloned().map(pair));
        let mut sessions: Vec<(Choice, u8, u8)> = self.sessions.iter().take(SESSIONS).cloned()
            .map(|c| {
                let rank = session_title_rank(&c.label, needle).unwrap_or(u8::MAX);
                (c, 2, rank)
            }).collect();
        sessions.sort_by_key(|(_, _, rank)| *rank);
        items.extend(sessions.into_iter().map(|(c, g, _)| (c, g)));
        items.extend(self.open.iter().cloned().map(|c| (c, 5)));
        items.extend(self.files.iter().cloned().map(|c| (c, 6)));
        rank_pairs(needle, items)
    }
}

/// fuzzysort's single-key scoring, over UTF-16 units and without accent folding (the port in
/// opencode-search does that with ICU; labels here are plain ids, titles and paths). Accents still
/// match through their lowercased code units. Ties keep the catalog's order.
mod fuzzy {
    pub fn lower_info(s: &str) -> (Vec<u16>, u32, bool) {
        let codes: Vec<u16> = s.to_lowercase().encode_utf16().collect();
        let (mut flags, mut space) = (0u32, false);
        for &c in &codes {
            if c == 32 { space = true; continue; }
            flags |= 1 << match c {
                97..=122 => c - 97,
                48..=57 => 26,
                0..=127 => 30,
                _ => 31,
            };
        }
        (codes, flags, space)
    }

    pub fn next_beginnings(s: &str) -> Vec<usize> {
        let units: Vec<u16> = s.encode_utf16().collect();
        let len = units.len();
        let (mut was_upper, mut was_alnum, mut begins) = (false, false, Vec::new());
        for (i, &c) in units.iter().enumerate() {
            let upper = (65..=90).contains(&c);
            let alnum = upper || (97..=122).contains(&c) || (48..=57).contains(&c);
            if (upper && !was_upper) || !was_alnum || !alnum { begins.push(i); }
            was_upper = upper;
            was_alnum = alnum;
        }
        let (mut last, mut at) = (begins.first().copied(), 0);
        (0..len).map(|i| match last {
            Some(l) if l > i => l,
            _ => { at += 1; last = begins.get(at).copied(); last.unwrap_or(len) }
        }).collect()
    }

    fn nx(next: &[usize], i: usize, end: usize) -> usize {
        next.get(i).copied().unwrap_or(end)
    }

    fn index_of(h: &[u16], needle: &[u16], from: usize) -> Option<usize> {
        if needle.is_empty() { return Some(from.min(h.len())); }
        (from..=h.len().checked_sub(needle.len())?).find(|&i| h[i..].starts_with(needle))
    }

    /// fuzzysort's strict(): the subsequence, a word-start-only pass, and a substring, scored
    /// with its gap, start and bonuses. Only the score is needed to order rows.
    pub fn strict(q: &[u16], lower: &[u16], next: &[usize]) -> Option<f64> {
        let (slen, tlen) = (q.len(), lower.len());
        if slen == 0 || tlen == 0 || slen > tlen { return None; }
        let mut simple = Vec::with_capacity(slen);
        let (mut si, mut ti) = (0, 0);
        loop {
            if q[si] == lower[ti] {
                simple.push(ti);
                si += 1;
                if si == slen { break; }
            }
            ti += 1;
            if ti >= tlen { return None; }
        }

        let mut si = 0;
        let mut success = false;
        let mut matches: Vec<usize> = Vec::with_capacity(slen);
        let mut ti = if simple[0] == 0 { 0 } else { nx(next, simple[0] - 1, tlen) };
        let mut backtrack = 0;
        if ti != tlen {
            loop {
                if ti >= tlen {
                    if si == 0 { break; }
                    backtrack += 1;
                    if backtrack > 200 { break; }
                    si -= 1;
                    let last = matches.pop().unwrap_or(0);
                    ti = nx(next, last, tlen);
                } else if q[si] == lower[ti] {
                    matches.push(ti);
                    si += 1;
                    if si == slen { success = true; break; }
                    ti += 1;
                } else {
                    ti = nx(next, ti, tlen);
                }
            }
        }

        let mut sub = if slen <= 1 { None } else { index_of(lower, q, simple[0]) };
        let mut is_sub_begin = sub.is_some_and(|i| i == 0 || nx(next, i - 1, tlen) == i);
        if let Some(found) = sub
            && !is_sub_begin
        {
            let mut i = 0;
            while i < next.len() {
                if i > found && (0..slen).all(|k| lower.get(i + k) == Some(&q[k])) {
                    sub = Some(i);
                    is_sub_begin = true;
                    break;
                }
                i = next[i];
            }
        }
        let best: Vec<usize> = match (success, sub) {
            (false, Some(at)) => (at..at + slen).collect(),
            (false, None) => simple,
            (true, Some(at)) if is_sub_begin => (at..at + slen).collect(),
            (true, _) => matches,
        };

        let mut score = 0.0;
        let mut groups = 0.0;
        for i in 1..slen {
            if best[i] as isize - best[i - 1] as isize != 1 {
                score -= best[i] as f64;
                groups += 1.0;
            }
        }
        let unmatched = best[slen - 1] as f64 - best[0] as f64 - (slen - 1) as f64;
        score -= (12.0 + unmatched) * groups;
        if best[0] != 0 { score -= (best[0] * best[0]) as f64 * 0.2; }
        if !success {
            score *= 1000.0;
        } else {
            let mut unique = 1;
            let mut i = nx(next, 0, tlen);
            while i < tlen {
                unique += 1;
                i = nx(next, i, tlen);
            }
            if unique > 24 { score *= ((unique - 24) * 10) as f64; }
        }
        let longer = (tlen as f64 - slen as f64) / 2.0;
        score -= longer;
        let bonus = 1.0 + (slen * slen) as f64;
        if sub.is_some() { score /= bonus; }
        if is_sub_begin { score /= bonus; }
        Some(score - longer)
    }

    /// fuzzysort's fastpriorityqueue: a min-heap on score, whose order for equal scores is the
    /// order the upstream results take.
    #[derive(Default)]
    pub struct Queue {
        e: Vec<(f64, usize)>,
        len: usize,
    }

    impl Queue {
        pub fn len(&self) -> usize {
            self.len
        }

        pub fn add(&mut self, r: (f64, usize)) {
            let mut a = self.len;
            if a < self.e.len() { self.e[a] = r; } else { self.e.push(r); }
            self.len += 1;
            while a > 0 {
                let v = (a - 1) >> 1;
                if r.0 >= self.e[v].0 { break; }
                self.e[a] = self.e[v];
                a = v;
            }
            self.e[a] = r;
        }

        pub fn poll(&mut self) -> Option<(f64, usize)> {
            if self.len == 0 { return None; }
            let top = self.e[0];
            self.len -= 1;
            self.e[0] = self.e[self.len];
            let v = self.e[0];
            let (mut a, mut c) = (0, 1);
            while c < self.len {
                let s = c + 1;
                a = c;
                if s < self.len && self.e[s].0 < self.e[c].0 { a = s; }
                self.e[(a - 1) >> 1] = self.e[a];
                c = 1 + (a << 1);
            }
            while a > 0 {
                let f = (a - 1) >> 1;
                if v.0 >= self.e[f].0 { break; }
                self.e[a] = self.e[f];
                a = f;
            }
            self.e[a] = v;
            Some(top)
        }
    }
}

/// The indices of labels that needle finds, best first. An empty needle keeps every row in its
/// input order (the composer doesn't filter an open list with an empty query).
pub fn rank(needle: &str, labels: &[&str]) -> Vec<usize> {
    if needle.is_empty() { return (0..labels.len()).collect(); }
    let (q, bits, _) = fuzzy::lower_info(needle.trim());
    if q.is_empty() { return (0..labels.len()).collect(); }
    let words: Vec<Vec<u16>> = if q.contains(&32) {
        q.split(|c| *c == 32).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect()
    } else {
        Vec::new()
    };
    let mut queue = fuzzy::Queue::default();
    for (i, label) in labels.iter().enumerate() {
        if label.is_empty() { continue; }
        let (lower, flags, _) = fuzzy::lower_info(label);
        if bits & flags != bits { continue; }
        let next = fuzzy::next_beginnings(label);
        let score = if words.is_empty() {
            match fuzzy::strict(&q, &lower, &next) {
                Some(s) => s,
                None => continue,
            }
        } else {
            let mut total = 0.0;
            let mut ok = true;
            for w in &words {
                match fuzzy::strict(w, &lower, &next) {
                    Some(s) => total += s / words.len() as f64,
                    None => { ok = false; break; }
                }
            }
            if !ok { continue; }
            total
        };
        queue.add((score, i));
    }
    let mut out = vec![0usize; queue.len()];
    for slot in out.iter_mut().rev() {
        *slot = queue.poll().map_or(0, |(_, i)| i);
    }
    out
}

/// fuzzysort::go over a stable list, with group order winning over score while each group keeps
/// its relative score order. Rust's sort is stable, so equal groups keep score/insertion order.
pub fn rank_pairs(needle: &str, mut items: Vec<(Choice, u8)>) -> Vec<Choice> {
    let labels: Vec<&str> = items.iter().map(|(c, _)| c.label.as_str()).collect();
    let found = if needle.is_empty() { (0..items.len()).collect() } else { rank(needle, &labels) };
    let mut rank_at = vec![usize::MAX; items.len()];
    for (rank, i) in found.into_iter().enumerate() {
        if i < rank_at.len() { rank_at[i] = rank; }
    }
    let mut kept: Vec<(Choice, u8, usize)> = items.drain(..).enumerate()
        .filter_map(|(i, (c, g))| (rank_at[i] != usize::MAX).then_some((c, g, rank_at[i])))
        .collect();
    kept.sort_by_key(|(_, g, r)| (*g, *r));
    kept.into_iter().map(|(c, _, _)| c).collect()
}

pub fn rank_choices(needle: &str, choices: &[Choice]) -> Vec<Choice> {
    rank_pairs(needle, choices.iter().cloned().map(|c| { let g = c.kind.group(); (c, g) }).collect())
}

/// Desktop's session-title word rank: 0 for the whole title, 1 when it starts with the query,
/// 2 when a later word does, and None when the words don't match in order.
pub fn session_title_rank(title: &str, query: &str) -> Option<u8> {
    let lower = title.to_lowercase();
    let query = query.to_lowercase();
    if lower == query { return Some(0); }
    let words: Vec<&str> = query.split(' ').collect();
    let titles: Vec<&str> = lower.split_whitespace().filter(|w| !w.is_empty()).collect();
    let start = (0..titles.len()).find(|&start| words.iter().enumerate()
        .all(|(i, w)| titles.get(start + i).is_some_and(|t| t.starts_with(w))))?;
    Some(if start == 0 { 1 } else { 2 })
}

/// The last server answer, with the query it answers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub query: String,
    pub paths: Vec<String>,
}

/// The file search's life: no list, waiting out typing, asking the server, or answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Files {
    #[default]
    Idle,
    Debouncing { attempt: u64, due: f64, last: Option<Found> },
    Loading { attempt: u64, due: f64, last: Option<Found> },
    Settled(Found),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Search {
    #[default]
    Closed,
    Active { query: String, files: Files },
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Seq(u64);

impl Seq {
    pub fn next(&mut self) -> u64 {
        let n = self.0;
        self.0 += 1;
        n
    }
}

pub enum Event<'a> {
    Changed { query: &'a str, server: bool, now: f64 },
    Closed,
    Due { now: f64 },
    Files { attempt: u64, paths: Option<Vec<String>> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    SearchFiles { attempt: u64, query: String },
    WakeAt(f64),
}

pub fn step(seq: &mut Seq, search: &mut Search, event: Event<'_>) -> Vec<Effect> {
    match event {
        Event::Changed { query, server, now } => changed(seq, search, query, server, now),
        Event::Closed => { *search = Search::Closed; Vec::new() }
        Event::Due { now } => due(search, now),
        Event::Files { attempt, paths } => {
            let Search::Active { query, files } = search else { return Vec::new() };
            if !matches!(files, Files::Loading { attempt: a, .. } if *a == attempt) {
                return Vec::new();
            }
            *files = Files::Settled(Found { query: query.clone(), paths: paths.unwrap_or_default() });
            Vec::new()
        }
    }
}

fn changed(seq: &mut Seq, search: &mut Search, query: &str, server: bool, now: f64) -> Vec<Effect> {
    let files = match std::mem::take(search) {
        Search::Active { query: was, files } => {
            if was == query { files } else { next_files(seq, files, query, now) }
        }
        Search::Closed => next_files(seq, Files::Idle, query, now),
    };
    let files = if server { files } else { Files::Idle };
    let effects = if let Files::Debouncing { due, .. } = &files { vec![Effect::WakeAt(*due)] } else { Vec::new() };
    *search = Search::Active { query: query.to_owned(), files };
    effects
}

/// Only paths are searched: an empty query or a spaced query is prose or a session title.
fn next_files(seq: &mut Seq, previous: Files, query: &str, now: f64) -> Files {
    if query.trim().is_empty() || query.chars().any(char::is_whitespace) {
        return Files::Idle;
    }
    let last = match previous {
        Files::Idle => None,
        Files::Debouncing { last, .. } | Files::Loading { last, .. } => last,
        Files::Settled(found) => Some(found),
    };
    Files::Debouncing { attempt: seq.next(), due: now + FILE_DEBOUNCE, last }
}

fn due(search: &mut Search, now: f64) -> Vec<Effect> {
    let Search::Active { query, files } = search else { return Vec::new() };
    let late = |due: f64| now + 1e-9 >= due;
    match files {
        Files::Debouncing { attempt, due, last } if late(*due) => {
            let (attempt, last) = (*attempt, last.take());
            *files = Files::Loading { attempt, due: now + TIMEOUT, last };
            vec![Effect::SearchFiles { attempt, query: query.clone() }, Effect::WakeAt(now + TIMEOUT)]
        }
        Files::Loading { due, .. } if late(*due) => {
            *files = Files::Settled(Found { query: query.clone(), paths: Vec::new() });
            Vec::new()
        }
        _ => Vec::new(),
    }
}

impl Search {
    /// The rows to list: this query's answer, or the last one's while the next search runs.
    pub fn files(&self) -> &[String] {
        let Search::Active { files, .. } = self else { return &[] };
        match files {
            Files::Idle => &[],
            Files::Debouncing { last, .. } | Files::Loading { last, .. } => last.as_ref().map_or(&[], |f| &f.paths),
            Files::Settled(found) => &found.paths,
        }
    }

    /// Stale rows stay on screen to keep the list's height, but can't be highlighted or picked.
    pub fn files_stale(&self, query: &str) -> bool {
        let Search::Active { files, .. } = self else { return true };
        match files {
            Files::Idle => true,
            Files::Debouncing { last, .. } | Files::Loading { last, .. } => last.as_ref().is_none_or(|f| f.query != query),
            Files::Settled(found) => found.query != query,
        }
    }

    pub fn next_due(&self) -> Option<f64> {
        let Search::Active { files, .. } = self else { return None };
        match files {
            Files::Debouncing { due, .. } | Files::Loading { due, .. } => Some(*due),
            Files::Settled(_) | Files::Idle => None,
        }
    }
}

/// The /api/fs/find query for a directory and file-name fragment.
pub fn find_path(directory: &str, query: &str) -> String {
    format!("/api/fs/find?location%5Bdirectory%5D={}&query={}", percent_encode(directory), percent_encode(query))
}

/// The paths in an /api/fs/find answer.
pub fn found_paths(v: &Value) -> Vec<String> {
    list(v).iter().filter_map(|f| f["path"].as_str().or_else(|| f.as_str()).map(str::to_owned)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::{Choice, Kind};

    fn choice(kind: Kind, id: &str, label: &str) -> Choice {
        Choice { id: id.into(), label: label.into(), kind }
    }

    #[test]
    fn catalog_enumerates_all_kinds_with_a_session_cap_and_group_order() {
        let mut cat = Catalog::default();
        cat.skills = vec![choice(Kind::Skill, "review", "review")];
        cat.agents = vec![choice(Kind::Agent, "build", "build")];
        cat.sessions = (0..7).map(|i| choice(Kind::Session, &format!("ses_{i}"), &format!("Chat {i}"))).collect();
        cat.references = vec![choice(Kind::Reference, "docs", "docs")];
        cat.open = vec![choice(Kind::File, "open.rs", "open.rs")];
        cat.files = vec![choice(Kind::File, "src/main.rs", "main.rs")];
        let rows = cat.rows("");
        assert_eq!(rows.len(), 10, "7 sessions cap to 5 and the other four kinds remain");
        assert_eq!(rows.iter().map(|c| c.kind).collect::<Vec<_>>(), vec![
            Kind::Skill, Kind::Agent,
            Kind::Session, Kind::Session, Kind::Session, Kind::Session, Kind::Session,
            Kind::Reference, Kind::File, Kind::File,
        ]);
        assert_eq!(rows[0].key(), "skill:review");
        assert_eq!(rows[1].key(), "agent:build");
        assert_eq!(rows[2].key(), "session:ses_0");
        assert_eq!(rows[7].key(), "reference:docs");
    }

    #[test]
    fn ranking_matches_upstream_fixture_and_keeps_group_order() {
        let choices = vec![
            choice(Kind::File, "src/main.rs", "main.rs"),
            choice(Kind::Agent, "build-agent", "build-agent"),
            choice(Kind::Skill, "builder", "builder"),
            choice(Kind::Agent, "build", "build"),
        ];
        let ranked = rank_choices("bui", &choices);
        // The skill's group wins; inside the agent group fuzzysort's score puts build first.
        assert_eq!(ranked.iter().map(|c| c.label.as_str()).collect::<Vec<_>>(), ["builder", "build", "build-agent"]);
        assert_eq!(ranked[0].kind, Kind::Skill);
        let empty = rank_choices("", &choices);
        assert_eq!(empty.len(), 4);
        assert_eq!(empty[0].kind, Kind::Skill);
        assert_eq!(empty[1].kind, Kind::Agent);
        assert_eq!(empty.last().unwrap().kind, Kind::File);
    }

    #[test]
    fn session_title_rank_prefers_whole_then_start_then_later_word() {
        assert_eq!(session_title_rank("My chat", "my chat"), Some(0));
        assert_eq!(session_title_rank("My chat", "my"), Some(1));
        assert_eq!(session_title_rank("My chat", "chat"), Some(2));
        assert_eq!(session_title_rank("My chat", "missing"), None);
    }

    #[test]
    fn file_search_fires_only_after_debounce_and_ignores_superseded_attempts() {
        let (mut seq, mut search) = (Seq::default(), Search::default());
        let effects = step(&mut seq, &mut search, Event::Changed { query: "bu", server: true, now: 0.0 });
        assert!(effects.iter().all(|e| !matches!(e, Effect::SearchFiles { .. })), "no request before the debounce");
        assert!(effects.contains(&Effect::WakeAt(FILE_DEBOUNCE)));
        assert!(search.files().is_empty());
        let effects = step(&mut seq, &mut search, Event::Due { now: 0.1 });
        let attempt = match effects.iter().find_map(|e| match e {
            Effect::SearchFiles { attempt, query } => Some((*attempt, query.as_str())),
            _ => None,
        }) {
            Some(v) => v,
            None => panic!("no search after the debounce: {effects:?}"),
        };
        assert_eq!(attempt.1, "bu");
        assert_eq!(search.files_stale("bu"), true, "a loading search answers no query yet");
        step(&mut seq, &mut search, Event::Files { attempt: attempt.0, paths: Some(vec!["src/build.rs".into()]) });
        assert_eq!(search.files(), ["src/build.rs"]);
        assert!(!search.files_stale("bu"));

        // A new query keeps the old rows visible but unpickable until the new answer lands.
        step(&mut seq, &mut search, Event::Changed { query: "ki", server: true, now: 1.0 });
        assert_eq!(search.files(), ["src/build.rs"]);
        assert!(search.files_stale("ki"));
        let effects = step(&mut seq, &mut search, Event::Due { now: 1.1 });
        let next = effects.iter().find_map(|e| match e {
            Effect::SearchFiles { attempt, .. } => Some(*attempt),
            _ => None,
        }).unwrap();
        assert_ne!(next, attempt.0, "each attempt has a fresh tag");
        step(&mut seq, &mut search, Event::Files { attempt: attempt.0, paths: Some(vec!["stale.rs".into()]) });
        assert_eq!(search.files(), ["src/build.rs"], "a late answer to the old attempt is ignored");
        step(&mut seq, &mut search, Event::Files { attempt: next, paths: Some(vec!["kiwi.rs".into()]) });
        assert_eq!(search.files(), ["kiwi.rs"]);
        assert!(!search.files_stale("ki"));
    }

    #[test]
    fn search_settles_empty_on_timeout_and_closed_forgets_rows() {
        let (mut seq, mut search) = (Seq::default(), Search::default());
        step(&mut seq, &mut search, Event::Changed { query: "zz", server: true, now: 0.0 });
        step(&mut seq, &mut search, Event::Due { now: 0.1 });
        step(&mut seq, &mut search, Event::Due { now: 10.1 });
        assert!(search.files().is_empty());
        assert!(!search.files_stale("zz"), "a timed-out answer is this query's empty answer");
        step(&mut seq, &mut search, Event::Changed { query: "ab", server: true, now: 11.0 });
        step(&mut seq, &mut search, Event::Due { now: 11.1 });
        step(&mut seq, &mut search, Event::Files { attempt: 1, paths: Some(vec!["ab.rs".into()]) });
        step(&mut seq, &mut search, Event::Closed);
        assert_eq!(search, Search::Closed);
        assert!(search.files().is_empty());
        step(&mut seq, &mut search, Event::Changed { query: "ab", server: true, now: 12.0 });
        assert!(search.files().is_empty(), "reopening searches again rather than reusing old rows");
    }

    #[test]
    fn empty_or_prose_query_skips_file_search() {
        let (mut seq, mut search) = (Seq::default(), Search::default());
        for query in ["", "  ", "two words"] {
            let effects = step(&mut seq, &mut search, Event::Changed { query, server: true, now: 0.0 });
            assert!(effects.is_empty(), "{query:?} must not search files: {effects:?}");
        }
        assert!(matches!(search, Search::Active { files: Files::Idle, .. }));
    }

    #[test]
    fn catalog_hydration_filters_hidden_and_primary_and_caps_sessions() {
        let agents = serde_json::json!({"data": [
            {"id":"hidden","name":"hidden","hidden":true},
            {"id":"primary","name":"primary","mode":"primary"},
            {"id":"build","name":"build"}
        ]});
        let skills = serde_json::json!({"data":[{"id":"review","name":"Review"}]});
        let refs = serde_json::json!({"data":[
            {"name":"docs","path":"docs","hidden":true},
            {"name":"api","path":"docs/api","source":{"type":"git","repository":"acme/api"}}
        ]});
        let sessions: Vec<serde_json::Value> = (0..7)
            .map(|i| serde_json::json!({"id":format!("ses_{i}"),"title":format!("Chat {i}"),"time":{"updated":i}}))
            .collect();
        let cat = Catalog::from_json("/work", &agents, &skills, &refs, &serde_json::json!({"data":sessions}), &["open.rs".into()]);
        assert_eq!(cat.directory, "/work");
        assert_eq!(cat.agents.len(), 1);
        assert_eq!(cat.agents[0].id, "build");
        assert_eq!(cat.skills.len(), 1);
        assert_eq!(cat.references.len(), 1);
        assert_eq!(cat.references[0].id, "docs/api");
        assert_eq!(cat.sessions.len(), SESSIONS);
        assert_eq!(cat.sessions[0].id, "ses_6");
        assert_eq!(cat.open.len(), 1);
    }
}
