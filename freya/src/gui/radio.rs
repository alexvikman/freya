//! Internet radio stations, which the server keeps for its users (see
//! `freya_server::stations`).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use freya_protocol::{ApiResult, RadioStation, Server};
use slint_interpreter::{Struct, Value};

use super::skin_state::string;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Station {
    pub name: String,
    pub url: String,
}

/// Optional metadata from the radio directory to enrich a saved station row.
#[derive(Default)]
pub struct StationMeta {
    pub logo: Option<slint::Image>,
    pub detail: String,
    pub quality: String,
}

type Reloaded = (u64, ApiResult<Vec<RadioStation>>);

pub struct Stations {
    /// The server that keeps them; without one, they are kept only while Freya runs.
    server: Option<Arc<dyn Server>>,
    list: Vec<Station>,
    /// Goes up with every change, so the skin's rows are only rebuilt after one.
    version: u64,
    reloaded: (Sender<Reloaded>, Receiver<Reloaded>),
    reload_gen: u64,
}

impl Stations {
    /// None yet: they come from the server once connected.
    pub fn new() -> Self {
        Self {
            server: None,
            list: Vec::new(),
            version: 0,
            reloaded: channel(),
            reload_gen: 0,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// Keeps the stations of `server`, which are `saved`, as it said when connected to.
    pub fn connect(&mut self, server: Arc<dyn Server>, saved: ApiResult<Vec<RadioStation>>) {
        self.server = Some(server);
        self.reload_gen += 1;
        self.keep(saved);
    }

    /// Reads the stations from the server again off the UI thread: they changed.
    pub fn reload(&mut self) {
        let Some(server) = self.server.clone() else {
            return;
        };
        self.reload_gen += 1;
        let generation = self.reload_gen;
        let tx = self.reloaded.0.clone();
        std::thread::Builder::new()
            .name("freya-stations-reload".into())
            .spawn(move || {
                let _ = tx.send((generation, server.stations()));
                crate::gui::wake();
            })
            .ok();
    }

    /// Applies any reloaded stations that arrived from the server.
    pub fn poll(&mut self) -> bool {
        let mut latest = None;
        while let Ok((generation, saved)) = self.reloaded.1.try_recv() {
            if generation == self.reload_gen {
                latest = Some(saved);
            }
        }
        if let Some(saved) = latest {
            self.keep(saved);
            return true;
        }
        false
    }

    fn keep(&mut self, saved: ApiResult<Vec<RadioStation>>) {
        match saved {
            Ok(saved) => {
                let next: Vec<Station> = saved
                    .into_iter()
                    .map(|station| Station {
                        name: station.name,
                        url: station.url,
                    })
                    .collect();
                if self.list != next {
                    self.list = next;
                    self.version += 1;
                }
            }
            Err(e) => log::warn!("could not read the radio stations: {e}"),
        }
    }

    pub fn get(&self, index: usize) -> Option<&Station> {
        self.list.get(index)
    }

    pub fn iter(&self) -> impl Iterator<Item = &Station> {
        self.list.iter()
    }

    /// Saves a station at the end. `url` may leave out "http://"; without a name, the station
    /// is named after its address's host.
    pub fn add(&mut self, name: &str, url: &str) -> Result<(), String> {
        let url = stream_url(url)?;
        let name = match name.trim() {
            "" => host(&url).to_owned(),
            name => name.to_owned(),
        };
        self.list.push(Station { name, url });
        self.version += 1;
        self.reload_gen += 1;
        self.save();
        Ok(())
    }

    /// Updates the `index`th station's name and address.
    pub fn edit(&mut self, index: usize, name: &str, url: &str) -> Result<(), String> {
        if index >= self.list.len() {
            return Err("No such station".to_owned());
        }
        let url = stream_url(url)?;
        let name = match name.trim() {
            "" => host(&url).to_owned(),
            name => name.to_owned(),
        };
        self.list[index] = Station { name, url };
        self.version += 1;
        self.reload_gen += 1;
        self.save();
        Ok(())
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.list.len() {
            self.list.remove(index);
            self.version += 1;
            self.reload_gen += 1;
            self.save();
        }
    }

    /// `StationRow`s for the skin. `playing` is the address of the station playing, if any.
    pub fn rows(
        &self,
        playing: Option<&str>,
        meta: &mut dyn FnMut(&str) -> StationMeta,
    ) -> Vec<Value> {
        self.list
            .iter()
            .map(|station| {
                let info = meta(&station.url);
                Value::Struct(Struct::from_iter([
                    ("name".to_owned(), string(&station.name)),
                    ("address".to_owned(), string(address(&station.url))),
                    ("url".to_owned(), string(&station.url)),
                    ("detail".to_owned(), string(info.detail)),
                    ("quality".to_owned(), string(info.quality)),
                    (
                        "logo".to_owned(),
                        Value::Image(info.logo.unwrap_or_default()),
                    ),
                    (
                        "playing".to_owned(),
                        Value::Bool(playing == Some(station.url.as_str())),
                    ),
                ]))
            })
            .collect()
    }

    /// Tells the server the stations, the window not waiting for it: the list here is changed
    /// already, and the server is told in order.
    fn save(&self) {
        let Some(server) = self.server.clone() else {
            return;
        };
        let stations: Vec<RadioStation> = self
            .list
            .iter()
            .map(|station| RadioStation {
                name: station.name.clone(),
                url: station.url.clone(),
            })
            .collect();
        crate::errands::run(move || {
            if let Err(e) = server.save_stations(&stations) {
                log::warn!("could not save the radio stations: {e}");
            }
        });
    }
}

/// A stream's address from what the user typed: "http://" is added when no scheme is given.
pub fn stream_url(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("No address given".to_owned());
    }
    let url = if text.contains("://") {
        text.to_owned()
    } else {
        format!("http://{text}")
    };
    if freya_audio::is_url(&url) {
        Ok(url)
    } else {
        Err(format!("Not a web address: {text}"))
    }
}

/// The address as shown: without "https://" and a trailing slash.
fn address(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.strip_suffix('/').unwrap_or(rest)
}

/// "somafm.com" for "https://somafm.com/groovesalad.pls".
fn host(url: &str) -> &str {
    address(url).split(['/', '?', '#']).next().unwrap_or(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_stations_by_address_and_shows_which_plays() {
        let mut stations = Stations::new();
        stations.add("", "radio.example.com:8000/live").unwrap();
        stations
            .add("Night Jazz", "https://jazz.example.org/")
            .unwrap();
        assert_eq!(
            stations.add("Nothing", "  ").unwrap_err(),
            "No address given"
        );
        let added = &stations.list[0];
        assert_eq!(added.name, "radio.example.com:8000");
        assert_eq!(added.url, "http://radio.example.com:8000/live");

        let rows = stations.rows(Some("https://jazz.example.org/"), &mut |_| {
            StationMeta::default()
        });
        let Some(Value::Struct(last)) = rows.last() else {
            panic!("a row per station");
        };
        assert_eq!(last.get_field("address"), Some(&string("jazz.example.org")));
        assert_eq!(last.get_field("playing"), Some(&Value::Bool(true)));
        assert_eq!(host("https://somafm.com/groovesalad.pls"), "somafm.com");

        stations
            .edit(1, "Late Night Jazz", "https://jazz2.example.org/")
            .unwrap();
        assert_eq!(stations.list[1].name, "Late Night Jazz");
        assert_eq!(stations.list[1].url, "https://jazz2.example.org/");

        stations.remove(0);
        assert_eq!(stations.list.len(), 1);
    }
}
