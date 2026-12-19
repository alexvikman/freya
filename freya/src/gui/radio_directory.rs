//! The server's radio directory, as the radio view browses it: the first page's rows and tags,
//! and the stations found by the tags and words chosen, a page at a time. The server is asked
//! on worker threads, and what it answers is taken on the next tick.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use freya_protocol::{
    DirectoryStation, RadioDirectoryStatus, RadioQuery, RadioResults, RadioShelf, RadioTag,
    RadioTagKind, Server,
};
use slint_interpreter::{Struct, Value};

use super::skin_state::string;

/// How many stations are asked for at once.
const PAGE: u32 = 60;
/// Pause before sending a typed search query, so fast typing does not flood the server.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
/// The kinds of tags, as their rows are shown, and how many of each the first page offers.
const KINDS: &[(RadioTagKind, &str, usize)] = &[
    (RadioTagKind::Quality, "Quality", 3),
    (RadioTagKind::Genre, "Genres", 30),
    (RadioTagKind::Country, "Countries", 30),
    (RadioTagKind::Language, "Languages", 20),
    (RadioTagKind::Era, "Decades", 7),
    (RadioTagKind::Format, "Formats", 7),
];

struct SearchJob {
    server: Arc<dyn Server>,
    asked: u64,
    query: RadioQuery,
}

enum Answer {
    /// The directory's state, first page and tags.
    Home(freya_protocol::ApiResult<(RadioDirectoryStatus, Vec<RadioShelf>, Vec<RadioTag>)>),
    /// The stations of the search asked as `asked`, from `offset` on.
    Found {
        asked: u64,
        offset: u32,
        results: freya_protocol::ApiResult<RadioResults>,
    },
}

pub struct Directory {
    server: Option<Arc<dyn Server>>,
    status: RadioDirectoryStatus,
    shelves: Vec<RadioShelf>,
    /// Every tag of the directory.
    tags: Vec<RadioTag>,
    /// Tag id → display name for O(1) lookups when building station rows.
    tag_names: HashMap<String, String>,
    /// Directory stations seen so far, indexed by stream URL, to enrich Saved stations and the
    /// player bar with logos, tags and quality.
    known: HashMap<String, DirectoryStation>,
    /// The words and tags looked for.
    text: String,
    chosen: Vec<String>,
    found: Vec<DirectoryStation>,
    total: u32,
    /// The tags of the stations found besides those chosen.
    refine: Vec<RadioTag>,
    /// The search asked last; answers to one before are left.
    asked: u64,
    /// Whether an answer is awaited for it.
    asking: bool,
    /// Pending debounced search text deadline.
    debounce: Option<Instant>,
    /// Single worker channel for searches, avoiding spawning an OS thread per keystroke.
    search_tx: Option<Sender<SearchJob>>,
    answers: (Sender<Answer>, Receiver<Answer>),
    /// Goes up with every change, so the skin's rows are only made again after one.
    version: u64,
}

impl Directory {
    pub fn new() -> Self {
        Self {
            server: None,
            status: RadioDirectoryStatus::default(),
            shelves: Vec::new(),
            tags: Vec::new(),
            tag_names: HashMap::new(),
            known: HashMap::new(),
            text: String::new(),
            chosen: Vec::new(),
            found: Vec::new(),
            total: 0,
            refine: Vec::new(),
            asked: 0,
            asking: false,
            debounce: None,
            search_tx: None,
            answers: channel(),
            version: 0,
        }
    }

    /// Browses the directory of `server` from now on.
    pub fn connect(&mut self, server: Arc<dyn Server>) {
        self.server = Some(server);
        self.reload();
    }

    /// Asks the server for the directory again: it changed, or the server is new.
    /// Fetches status, shelves and tags concurrently to save two round trips.
    pub fn reload(&mut self) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let answers = self.answers.0.clone();
        std::thread::Builder::new()
            .name("freya-radio-home".into())
            .spawn(move || {
                let home = std::thread::scope(|scope| {
                    let s1 = Arc::clone(&server);
                    let s2 = Arc::clone(&server);
                    let s3 = Arc::clone(&server);
                    let status = scope.spawn(move || s1.radio_directory());
                    let shelves = scope.spawn(move || s2.radio_shelves());
                    let tags = scope.spawn(move || s3.radio_tags());
                    let status = status.join().unwrap_or_else(|_| {
                        Err(freya_protocol::ApiError("radio status failed".into()))
                    })?;
                    let shelves = shelves.join().unwrap_or_else(|_| {
                        Err(freya_protocol::ApiError("radio shelves failed".into()))
                    })?;
                    let tags = tags.join().unwrap_or_else(|_| {
                        Err(freya_protocol::ApiError("radio tags failed".into()))
                    })?;
                    Ok((status, shelves, tags))
                });
                let _ = answers.send(Answer::Home(home));
                crate::gui::wake();
            })
            .ok();
        if self.is_searching() {
            self.debounce = None;
            self.search(0);
        }
    }

    /// Tells the server that the station `id` was played, the window not waiting for it.
    pub fn played(&self, id: &str) {
        if let Some(server) = self.server.clone() {
            let id = id.to_owned();
            crate::errands::run(move || {
                if let Err(e) = server.radio_played(&id) {
                    log::debug!("could not tell the server of a play: {e}");
                }
            });
        }
    }

    /// Whether words or tags are looked for, rather than the first page shown.
    pub fn is_searching(&self) -> bool {
        !self.text.trim().is_empty() || !self.chosen.is_empty()
    }

    pub fn find(&mut self, text: &str) {
        if self.text != text {
            self.text = text.to_owned();
            if self.text.trim().is_empty() {
                self.debounce = None;
                self.start();
            } else {
                // Keep UI responsive immediately and wait briefly for typing to pause.
                self.asked += 1;
                self.asking = true;
                self.debounce = Some(Instant::now() + SEARCH_DEBOUNCE);
                self.version += 1;
            }
        }
    }

    /// Looks for the tag `id` too, or no longer.
    pub fn toggle_tag(&mut self, id: &str) {
        self.debounce = None;
        match self.chosen.iter().position(|t| t == id) {
            Some(at) => {
                self.chosen.remove(at);
            }
            None => self.chosen.push(id.to_owned()),
        }
        self.start();
    }

    /// Looks for the tags of the first page's `index`th row.
    pub fn show_shelf(&mut self, index: usize) {
        let Some(shelf) = self.shelves.get(index) else {
            return;
        };
        if shelf.tags.is_empty() {
            return;
        }
        self.debounce = None;
        self.chosen = shelf.tags.clone();
        self.text.clear();
        self.start();
    }

    /// Back to the first page.
    pub fn clear(&mut self) {
        self.debounce = None;
        self.text.clear();
        self.chosen.clear();
        self.start();
    }

    /// Asks for more of the stations found, when there are more and none are being asked for.
    pub fn more(&mut self) {
        if self.is_searching()
            && !self.asking
            && self.debounce.is_none()
            && (self.found.len() as u32) < self.total
        {
            self.search(self.found.len() as u32);
        }
    }

    /// A new search, from its first station.
    fn start(&mut self) {
        self.asked += 1;
        self.found.clear();
        self.total = 0;
        self.refine.clear();
        self.version += 1;
        if self.is_searching() {
            self.search(0);
        } else {
            self.asking = false;
        }
    }

    fn ensure_worker(&mut self) -> &Sender<SearchJob> {
        if self.search_tx.is_none() {
            let (tx, rx) = channel::<SearchJob>();
            let answers = self.answers.0.clone();
            std::thread::Builder::new()
                .name("freya-radio-search".into())
                .spawn(move || {
                    while let Ok(mut job) = rx.recv() {
                        // Coalesce bursty jobs: jump straight to the most recent queued request.
                        while let Ok(newer) = rx.try_recv() {
                            job = newer;
                        }
                        let offset = job.query.offset;
                        let results = job.server.radio_search(&job.query);
                        if answers
                            .send(Answer::Found {
                                asked: job.asked,
                                offset,
                                results,
                            })
                            .is_err()
                        {
                            break;
                        }
                        crate::gui::wake();
                    }
                })
                .ok();
            self.search_tx = Some(tx);
        }
        self.search_tx.as_ref().expect("search worker")
    }

    fn search(&mut self, offset: u32) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let query = RadioQuery {
            text: self.text.clone(),
            tags: self.chosen.clone(),
            offset,
            limit: PAGE,
        };
        let asked = self.asked;
        self.asking = true;
        let tx = self.ensure_worker();
        let _ = tx.send(SearchJob {
            server,
            asked,
            query,
        });
    }

    /// Takes what the server answered and fires any due debounced search.
    /// Returns whether anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(deadline) = self.debounce
            && Instant::now() >= deadline
        {
            self.debounce = None;
            if self.is_searching() {
                self.search(0);
            } else {
                self.asking = false;
                changed = true;
            }
        }
        while let Ok(answer) = self.answers.1.try_recv() {
            match answer {
                Answer::Home(Ok((status, shelves, tags))) => {
                    self.status = status;
                    for shelf in &shelves {
                        for station in &shelf.stations {
                            self.remember(station);
                        }
                    }
                    self.shelves = shelves;
                    self.tags = tags;
                    self.rebuild_tag_names();
                    changed = true;
                }
                Answer::Home(Err(e)) => log::warn!("could not read the radio directory: {e}"),
                Answer::Found {
                    asked,
                    offset,
                    results,
                } if asked == self.asked => {
                    self.asking = false;
                    match results {
                        Ok(results) => {
                            for station in &results.stations {
                                self.remember(station);
                            }
                            if offset == 0 {
                                self.found = results.stations;
                                self.refine = results.tags;
                                self.rebuild_tag_names();
                            } else if offset as usize == self.found.len() {
                                self.found.extend(results.stations);
                            }
                            self.total = results.total;
                        }
                        Err(e) => log::warn!("could not search the radio directory: {e}"),
                    }
                    changed = true;
                }
                Answer::Found { .. } => {}
            }
        }
        if changed {
            self.version += 1;
        }
        changed
    }

    /// Remembers a directory station by its URL so saved stations and the player bar can
    /// reuse its logo, quality and genres.
    pub fn remember(&mut self, station: &DirectoryStation) {
        self.known
            .insert(station.url.to_ascii_lowercase(), station.clone());
    }

    /// Looks up cached directory metadata for a station URL.
    pub fn by_url(&self, url: &str) -> Option<&DirectoryStation> {
        self.known.get(&url.to_ascii_lowercase())
    }

    /// Formats a station's metadata (`logo_url`, `detail`, `quality`) for saved station rows.
    pub fn station_info(&self, url: &str) -> Option<(Option<&str>, String, String)> {
        let station = self.by_url(url)?;
        Some((
            station.logo.as_deref(),
            self.detail(station),
            quality(station),
        ))
    }

    fn rebuild_tag_names(&mut self) {
        self.tag_names.clear();
        for tag in self.tags.iter().chain(&self.refine) {
            self.tag_names
                .entry(tag.id.clone())
                .or_insert_with(|| tag.name.clone());
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether a debounced search is currently pending (so ticks stay responsive).
    pub fn has_pending_search(&self) -> bool {
        self.debounce.is_some()
    }

    /// The `index`th station shown: of those found, or of the first page's rows one after the
    /// other.
    pub fn get(&self, index: usize) -> Option<&DirectoryStation> {
        if self.is_searching() {
            self.found.get(index)
        } else {
            self.shelves.iter().flat_map(|s| &s.stations).nth(index)
        }
    }

    /// Builds only the `found` station rows (e.g. when only logos arrived).
    pub fn found_rows(
        &self,
        saved: &HashSet<String>,
        playing: &dyn Fn(&str) -> bool,
        logo: &mut dyn FnMut(&str) -> Option<slint::Image>,
    ) -> Vec<Value> {
        let mut row = |station: &DirectoryStation| self.station_row(station, saved, playing, logo);
        if self.is_searching() {
            self.found.iter().map(&mut row).collect()
        } else {
            self.shelves
                .iter()
                .flat_map(|s| &s.stations)
                .map(&mut row)
                .collect()
        }
    }

    /// What the skin shows of it: the stations shown, as `DirectoryStationRow`s, and the first
    /// page's rows, given which stations the server keeps, whether a station plays, and the
    /// logos at hand; the tags to choose and those chosen.
    pub fn rows(
        &self,
        saved: &HashSet<String>,
        playing: &dyn Fn(&str) -> bool,
        logo: &mut dyn FnMut(&str) -> Option<slint::Image>,
    ) -> Rows {
        let searching = self.is_searching();
        let mut shelves = Vec::new();
        let found: Vec<Value> = if searching {
            self.found
                .iter()
                .map(|station| self.station_row(station, saved, playing, logo))
                .collect()
        } else {
            let mut first = 0;
            let mut rows = Vec::new();
            for shelf in &self.shelves {
                shelves.push(Value::Struct(Struct::from_iter([
                    ("title".to_owned(), string(&shelf.title)),
                    ("first".to_owned(), Value::Number(first as f64)),
                    (
                        "count".to_owned(),
                        Value::Number(shelf.stations.len() as f64),
                    ),
                    ("tagged".to_owned(), Value::Bool(!shelf.tags.is_empty())),
                ])));
                first += shelf.stations.len();
                rows.extend(
                    shelf
                        .stations
                        .iter()
                        .map(|station| self.station_row(station, saved, playing, logo)),
                );
            }
            rows
        };
        let offered = if searching { &self.refine } else { &self.tags };
        let tags: Vec<Value> = KINDS
            .iter()
            .filter_map(|&(kind, title, most)| {
                let rows: Vec<Value> = offered
                    .iter()
                    .filter(|t| t.kind == kind)
                    .take(most)
                    .map(|t| tag_row(t, false))
                    .collect();
                (!rows.is_empty()).then(|| {
                    Value::Struct(Struct::from_iter([
                        ("kind".to_owned(), string(kind.prefix())),
                        ("title".to_owned(), string(title)),
                        ("tags".to_owned(), super::skin_state::model(rows)),
                    ]))
                })
            })
            .collect();
        let chosen = self
            .chosen
            .iter()
            .map(|id| tag_row(&self.tag(id), true))
            .collect();
        Rows {
            found,
            shelves,
            tags,
            chosen,
        }
    }

    fn station_row(
        &self,
        station: &DirectoryStation,
        saved: &HashSet<String>,
        playing: &dyn Fn(&str) -> bool,
        logo: &mut dyn FnMut(&str) -> Option<slint::Image>,
    ) -> Value {
        let logo = station.logo.as_deref().and_then(logo);
        Value::Struct(Struct::from_iter([
            ("logo".to_owned(), Value::Image(logo.unwrap_or_default())),
            ("name".to_owned(), string(&station.name)),
            ("detail".to_owned(), string(self.detail(station))),
            ("quality".to_owned(), string(quality(station))),
            (
                "saved".to_owned(),
                Value::Bool(saved.contains(&station.url)),
            ),
            ("playing".to_owned(), Value::Bool(playing(&station.url))),
            ("featured".to_owned(), Value::Bool(station.featured)),
        ]))
    }

    /// How the directory and the search go, for the skin.
    pub fn values(&self) -> Vec<(&'static str, Value)> {
        let total = if self.is_searching() {
            f64::from(self.total)
        } else {
            -1.0
        };
        vec![
            ("directory", string(&self.status.state)),
            ("summary", string(self.summary())),
            ("total", Value::Number(total)),
            ("query", string(&self.text)),
            ("searching", Value::Bool(self.asking)),
        ]
    }

    /// The tag `id`, as the directory names it.
    fn tag(&self, id: &str) -> RadioTag {
        let name = self.tag_name(id).to_owned();
        let stations = self
            .tags
            .iter()
            .chain(&self.refine)
            .find(|t| t.id == id)
            .map_or(0, |t| t.stations);
        RadioTag {
            id: id.to_owned(),
            kind: RadioTagKind::of(id).unwrap_or(RadioTagKind::Genre),
            name,
            stations,
        }
    }

    fn tag_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.tag_names
            .get(id)
            .map(String::as_str)
            .unwrap_or_else(|| id.split_once(':').map_or(id, |(_, name)| name))
    }

    /// "Jazz · Italy · Italian": a station's tags but its quality, the first few.
    pub fn detail(&self, station: &DirectoryStation) -> String {
        let mut names: Vec<&str> = Vec::new();
        let mut genres = 0;
        for id in &station.tags {
            let kind = RadioTagKind::of(id);
            if kind == Some(RadioTagKind::Quality) {
                continue;
            }
            if matches!(kind, Some(RadioTagKind::Genre)) {
                genres += 1;
                if genres > 3 {
                    continue;
                }
            }
            names.push(self.tag_name(id));
            if names.len() == 5 {
                break;
            }
        }
        names.join(" · ")
    }

    /// "45,012 stations", or how the directory goes.
    fn summary(&self) -> String {
        let stations = self.status.stations;
        match self.status.state.as_str() {
            "loading" if stations == 0 => "Fetching stations…".to_owned(),
            "loading" => format!("{} stations · fetching more…", thousands(stations)),
            "off" => format!("{} stations picked by Freya", thousands(stations)),
            _ if stations == 0 => String::new(),
            _ => format!("{} stations", thousands(stations)),
        }
    }
}

/// The skin's rows of the directory.
pub struct Rows {
    pub found: Vec<Value>,
    pub shelves: Vec<Value>,
    pub tags: Vec<Value>,
    pub chosen: Vec<Value>,
}

/// A `RadioTagRow`.
fn tag_row(tag: &RadioTag, chosen: bool) -> Value {
    Value::Struct(Struct::from_iter([
        ("id".to_owned(), string(&tag.id)),
        ("name".to_owned(), string(&tag.name)),
        ("kind".to_owned(), string(tag.kind.prefix())),
        (
            "stations".to_owned(),
            Value::Number(f64::from(tag.stations)),
        ),
        ("chosen".to_owned(), Value::Bool(chosen)),
    ]))
}

/// "Hi-Res", "Lossless" or "320 kbps".
pub fn quality(station: &DirectoryStation) -> String {
    if station.tags.iter().any(|t| t == "quality:hi-res") {
        "Hi-Res".to_owned()
    } else if station.tags.iter().any(|t| t == "quality:lossless") {
        "Lossless".to_owned()
    } else if station.bitrate > 0 {
        format!("{} kbps", station.bitrate)
    } else {
        String::new()
    }
}

/// "45,012".
fn thousands(n: u32) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_qualities_read_well() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(45_012), "45,012");
        assert_eq!(thousands(1_234_567), "1,234,567");
        let mut station = DirectoryStation {
            id: "x".into(),
            name: "X".into(),
            url: "https://x.example.org/".into(),
            homepage: None,
            logo: None,
            tags: vec!["quality:lossless".into(), "genre:jazz".into()],
            codec: "FLAC".into(),
            bitrate: 0,
            featured: false,
        };
        assert_eq!(quality(&station), "Lossless");
        station.tags.insert(0, "quality:hi-res".into());
        assert_eq!(quality(&station), "Hi-Res");
        station.tags.clear();
        station.bitrate = 320;
        assert_eq!(quality(&station), "320 kbps");
    }

    #[test]
    fn find_debounces_typing_and_clears_immediately() {
        let mut dir = Directory::new();
        dir.find("jaz");
        assert!(dir.has_pending_search());
        assert!(dir.is_searching());
        dir.find("");
        assert!(!dir.has_pending_search());
        assert!(!dir.is_searching());
    }

    #[test]
    fn remembers_station_metadata_by_url() {
        let mut dir = Directory::new();
        dir.tags = vec![RadioTag {
            id: "genre:jazz".into(),
            kind: RadioTagKind::Genre,
            name: "Jazz".into(),
            stations: 10,
        }];
        dir.rebuild_tag_names();
        let station = DirectoryStation {
            id: "freya:test".into(),
            name: "Test Jazz".into(),
            url: "https://Radio.Example.org/Stream".into(),
            homepage: None,
            logo: Some("https://radio.example.org/logo.png".into()),
            tags: vec!["quality:lossless".into(), "genre:jazz".into()],
            codec: "FLAC".into(),
            bitrate: 0,
            featured: true,
        };
        dir.remember(&station);
        let (logo, detail, qual) = dir
            .station_info("https://radio.example.org/stream")
            .unwrap();
        assert_eq!(logo, Some("https://radio.example.org/logo.png"));
        assert_eq!(detail, "Jazz");
        assert_eq!(qual, "Lossless");
    }
}
