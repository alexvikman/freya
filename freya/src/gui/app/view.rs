//! What the skin is told: the state written into it on every refresh, the log, and About.

use super::*;

/// How often Settings is told anew how much music is kept, while it shows.
const STREAM_CACHE_EVERY: Duration = Duration::from_secs(5);

impl App {
    /// Writes current state into the skin.
    pub fn refresh(&mut self) {
        let chosen = self.server_chosen();
        let playing = self.player.status().state == PlaybackState::Playing;
        if let Some(tray) = &mut self.tray {
            tray.update(self.settings.close_minimizes, playing);
        }
        let playing_station = self.playing_station();
        let playing_stream = self.playing_stream();
        let status = self.player.status();
        let connecting = self.is_connecting(&status);
        let pending_title = self.pending_station.as_ref().map(|p| p.name.as_str());
        let view = &mut self.view;
        let ui = &view.ui;
        view.visualizer.update(
            ui,
            &self.player,
            status.state == PlaybackState::Playing && !self.window_hidden,
            &self.settings.visualizer_mode,
            !self.window_hidden,
        );
        view.visualizer.show_fps(ui, self.settings.visualizer_fps);
        let mut values = skin_state::player_values(
            &status,
            self.track.as_ref(),
            &self.playlist,
            self.player.volume(),
            connecting,
            pending_title,
        );
        values.push(("muted", Value::Bool(self.muted.is_some())));
        values.push(("error", skin_state::string(&self.error)));
        view.player_out.write(ui, values);
        if let Some(media) = &mut self.system_media {
            let track = status.track.as_deref().or(self.track.as_deref());
            media.update(
                &status,
                track,
                self.cover_file.as_deref(),
                self.player.volume(),
            );
        }
        if view.playlist_out.available {
            if self.playlist_dirty {
                view.rows.sync(&self.playlist);
                self.playlist_dirty = false;
            }
            let values = skin_state::playlist_values(
                &self.playlist,
                self.settings.shuffle,
                self.settings.repeat,
            );
            view.playlist_out.write(ui, values);
        }
        let eq = &self.settings.equalizer;
        if view.eq_out.available {
            if view.eq_bands_shown != Some(eq.bands_db) {
                let values: Vec<Value> = eq
                    .bands_db
                    .iter()
                    .map(|&db| Value::Number(f64::from(db)))
                    .collect();
                let _ = ui.set_global_property(
                    "Equalizer",
                    "bands",
                    Value::Model(ModelRc::new(VecModel::from(values))),
                );
                view.eq_bands_shown = Some(eq.bands_db);
            }
            view.eq_out.write(
                ui,
                vec![
                    ("enabled", Value::Bool(eq.enabled)),
                    ("preamp", Value::Number(f64::from(eq.preamp_db))),
                    ("preset-name", skin_state::string(eq.preset_name())),
                ],
            );
        }
        if view.library_out.available {
            let playing = status
                .track
                .as_ref()
                .filter(|_| status.state != PlaybackState::Stopped)
                .map(|track| (track.path.as_path(), track.start));
            self.library.set_playing(playing);
            let folders = self.library.folders();
            self.library
                .show_folders(ui, &folders, self.folders_draft.as_deref());
            view.library_out.write(ui, self.library.values());
        }
        if view.playlists_out.available {
            let shown = self.shown_playlist;
            let synced = Some((self.playlists.version(), shown));
            if view.playlists_synced != synced {
                let all: Vec<(String, &[Entry], Option<SystemTime>)> = (0..self.playlists.len())
                    .filter_map(|i| Some((self.playlists.get(i)?, self.playlists.created(i))))
                    .map(|(p, created)| (p.name.clone(), p.entries.as_slice(), created))
                    .collect();
                self.library.set_playlists(&all);
                let playlist = shown.and_then(|i| self.playlists.get(i));
                self.library.show_playlist(
                    playlist.map(|p| p.name.as_str()),
                    playlist.map_or(&[][..], |p| &p.entries),
                );
                view.playlist_list_rows.sync(self.playlists.rows());
                let tracks = shown
                    .and_then(|i| self.playlists.get(i))
                    .map(|p| {
                        p.entries
                            .iter()
                            .enumerate()
                            .map(|(i, e)| skin_state::track_row(i, e, false))
                            .collect()
                    })
                    .unwrap_or_default();
                view.playlist_track_rows.sync(tracks);
                view.playlists_synced = synced;
            }
            let summary = shown.map(|i| self.playlists.summary(i)).unwrap_or_default();
            view.playlists_out.write(
                ui,
                vec![
                    ("shown", Value::Number(shown.map_or(-1.0, |i| i as f64))),
                    ("summary", skin_state::string(summary)),
                    ("error", skin_state::string(&self.playlists_error)),
                    ("page", self.library.playlist_page_value()),
                    ("draft", self.library.playlist_draft_value()),
                ],
            );
        }
        if view.recents_out.available {
            // Only while shown: it asks the server.
            let shown = matches!(
                ui.get_global_property("App", "view"),
                Ok(Value::String(shown)) if shown == "recents"
            );
            // Opened again: what other devices played since is read too.
            if shown && !view.recents_shown {
                self.recents.changed();
            }
            view.recents_shown = shown;
            if shown {
                let made = (0..self.playlists.len())
                    .filter_map(|i| {
                        let playlist = self.playlists.get(i)?;
                        Some((playlist.name.clone(), self.playlists.created(i)?))
                    })
                    .collect();
                self.recents.set_made(made);
                let on_network = self.library.remote().is_some();
                if let Some(rows) = self.recents.poll(self.library.api(), on_network) {
                    view.recents_rows.sync(rows);
                }
            }
            view.recents_out.write(ui, self.recents.values());
        }
        if view.radio_out.available {
            let mut values = vec![("error", skin_state::string(&self.radio_error))];
            values.extend(self.radio.values());
            view.radio_out.write(ui, values);

            let far_only = self.library.elsewhere();
            let stations_key = (
                self.stations.version(),
                self.radio.version(),
                self.radio_logos.version(),
                playing_station.clone(),
            );
            if view.stations_shown.as_ref() != Some(&stations_key) {
                let radio = &self.radio;
                let logos = &mut self.radio_logos;
                let rows = self.stations.rows(playing_station.as_deref(), &mut |url| {
                    let Some((logo_url, detail, quality)) = radio.station_info(url) else {
                        return radio::StationMeta::default();
                    };
                    let logo = logo_url.and_then(|u| logos.get(u, far_only));
                    radio::StationMeta {
                        logo,
                        detail,
                        quality,
                    }
                });
                view.station_rows.sync(rows);
                view.stations_shown = Some(stations_key);
            }

            let shown = (
                self.radio.version(),
                self.stations.version(),
                playing_stream.clone(),
            );
            let full_rebuild = view.directory_shown.as_ref() != Some(&shown);
            let logos_changed = view.directory_logos_version != self.radio_logos.version();
            if full_rebuild || logos_changed {
                let saved: HashSet<String> = self.stations.iter().map(|s| s.url.clone()).collect();
                let streams = &self.station_streams;
                let playing = |url: &str| {
                    playing_stream.as_deref().is_some_and(|stream| {
                        url == stream || streams.get(url).is_some_and(|s| s == stream)
                    })
                };
                let logos = &mut self.radio_logos;
                if full_rebuild {
                    let rows = self
                        .radio
                        .rows(&saved, &playing, &mut |url| logos.get(url, far_only));
                    let [found, shelves, tags, chosen] = &mut view.directory_rows;
                    found.sync(rows.found);
                    shelves.sync(rows.shelves);
                    tags.sync(rows.tags);
                    chosen.sync(rows.chosen);
                    view.directory_shown = Some(shown);
                } else {
                    let found_rows = self
                        .radio
                        .found_rows(&saved, &playing, &mut |url| logos.get(url, far_only));
                    view.directory_rows[0].sync(found_rows);
                }
                view.directory_logos_version = self.radio_logos.version();
            }
        }
        if !view.icon_set {
            view.icon_set = app_icon::set_window_icon(ui.window());
        }
        let title_bar = view.title_bar.update(ui);
        let lastfm = self.lastfm.status();
        match lastfm.state {
            lastfm::State::Connected => self.settings.lastfm_user = Some(lastfm.user.clone()),
            lastfm::State::Disconnected => self.settings.lastfm_user = None,
            // Unreadable keeps the user: the session may be readable next time.
            _ => {}
        }
        let (remote, name, address) = self.library.source_shown();
        let (state, error) = self.library.server_state();
        let mut server = vec![
            ("remote", Value::Bool(remote)),
            ("name", skin_state::string(name)),
            ("address", skin_state::string(address)),
            ("state", skin_state::string(state)),
            ("error", skin_state::string(error)),
            (
                "network",
                Value::Bool(self.library.server_settings().is_none_or(|s| s.network)),
            ),
            ("chosen", Value::Bool(chosen)),
            (
                "start-at-login",
                Value::Bool(
                    self.library
                        .server_settings()
                        .is_none_or(|s| s.start_at_login),
                ),
            ),
            ("here", Value::Bool(self.server_here)),
        ];
        server.extend(self.server.values());
        server.extend(self.server.backup_values(self.library.backup()));
        view.server_out.write(ui, server);
        view.lastfm_out.write(
            ui,
            vec![
                ("state", skin_state::string(lastfm.state.name())),
                ("user", skin_state::string(&lastfm.user)),
                ("scrobbling", Value::Bool(self.settings.lastfm_scrobbling)),
                ("waiting", Value::Number(lastfm.waiting as f64)),
                ("error", skin_state::string(&lastfm.error)),
            ],
        );
        if view.updates_out.available {
            let mut values = self.updater.values();
            values.push((
                "check-automatically",
                Value::Bool(self.settings.check_for_updates),
            ));
            view.updates_out.write(ui, values);
        }
        let activities_raw = self.activities_raw();
        let log_level = self.log_level;
        let view = &mut self.view;
        let ui = &view.ui;
        if view.activities_shown != activities_raw {
            let rows = activities_raw
                .iter()
                .map(|(title, detail, cancel)| {
                    Value::Struct(slint_interpreter::Struct::from_iter([
                        ("title".to_owned(), skin_state::string(title)),
                        ("detail".to_owned(), skin_state::string(detail)),
                        ("cancel".to_owned(), skin_state::string(cancel)),
                    ]))
                })
                .collect();
            view.activity_rows.sync(rows);
            view.activities_shown = activities_raw;
        }
        // Only while shown: a scan logs a lot.
        let log_shown = matches!(
            ui.get_global_property("App", "view"),
            Ok(Value::String(shown)) if shown == "activity"
        );
        if log_shown && self.log_from_server {
            let remote = self.library.remote();
            if let Some(lines) = self.server_log.poll(remote, log_level) {
                view.log_shown = None;
                view.log_rows.sync(lines);
            }
        } else {
            let logged = (log_level, crate::log_capture::count());
            if log_shown && view.log_shown != Some(logged) {
                view.log_shown = Some(logged);
                view.log_rows.sync(log_rows(log_level));
            }
        }
        let settings_shown = matches!(
            ui.get_global_property("App", "view"),
            Ok(Value::String(shown)) if shown == "settings"
        );
        while let Ok(told) = view.stream_cache_rx.1.try_recv() {
            view.stream_cache_shown = Some((Instant::now(), told));
            view.stream_cache_checking = false;
        }
        let stale = view
            .stream_cache_shown
            .as_ref()
            .is_none_or(|(at, _)| at.elapsed() >= STREAM_CACHE_EVERY);
        if settings_shown && stale && !view.stream_cache_checking {
            view.stream_cache_checking = true;
            let chosen_gb = self.settings.stream_cache_gb;
            let tx = view.stream_cache_rx.0.clone();
            if std::thread::Builder::new()
                .name("freya-cache-size".into())
                .spawn(move || {
                    let _ = tx.send(crate::stream_cache::describe(chosen_gb));
                })
                .is_err()
            {
                view.stream_cache_checking = false;
            }
        }
        let stream_cache_used = view
            .stream_cache_shown
            .as_ref()
            .map(|(_, told)| told.clone())
            .unwrap_or_default();
        if view.audio_devices_shown.as_ref() != Some(&self.audio_devices) {
            let rows = self.audio_devices.iter().map(skin_state::string).collect();
            view.audio_devices_rows.sync(rows);
            view.audio_devices_shown = Some(self.audio_devices.clone());
        }
        view.app_out.write(
            ui,
            vec![
                (
                    "audio-device",
                    skin_state::string(self.settings.audio_device.as_deref().unwrap_or_default()),
                ),
                (
                    "stream-cache",
                    skin_state::string(
                        self.settings
                            .stream_cache_gb
                            .map_or_else(|| "auto".to_owned(), |gb| gb.to_string()),
                    ),
                ),
                ("stream-cache-used", skin_state::string(stream_cache_used)),
                (
                    "stream-quality",
                    skin_state::string(self.settings.stream_quality.clone()),
                ),
                (
                    "window-buttons-width",
                    Value::Number(f64::from(title_bar.buttons_width)),
                ),
                ("window-controls", Value::Bool(title_bar.controls)),
                ("window-maximized", Value::Bool(ui.window().is_maximized())),
                ("theme", skin_state::string(&self.settings.theme)),
                (
                    "close-minimizes",
                    Value::Bool(self.settings.close_minimizes),
                ),
                (
                    "equalizer-visible",
                    Value::Bool(self.settings.equalizer_visible),
                ),
                ("can-go-back", Value::Bool(self.history.can_go_back())),
                ("can-go-forward", Value::Bool(self.history.can_go_forward())),
                ("log-level", skin_state::string(level_name(log_level))),
                (
                    "log-source",
                    skin_state::string(if self.log_from_server {
                        "server"
                    } else {
                        "freya"
                    }),
                ),
            ],
        );
    }

    /// Shows what was logged at `level` ("debug", "info", "warning" or "error") or worse.
    pub fn set_log_level(&mut self, level: &str) {
        if let Some(level) = level_of(level) {
            self.log_level = level;
        }
    }

    /// Shows Freya's log, or, for an admin, the server's: "freya" or "server".
    pub fn set_log_source(&mut self, source: &str) {
        let server = source == "server" && self.server.is_admin();
        if server != self.log_from_server {
            self.log_from_server = server;
            self.server_log.forget();
            self.view.log_shown = None;
        }
    }

    /// What Freya does in the background, as raw tuples for change detection.
    pub(super) fn activities_raw(&self) -> Vec<(String, String, &'static str)> {
        let mut activities = self.library.activities();
        let lastfm = self.lastfm.status();
        if lastfm.waiting > 0 {
            let detail = if lastfm.error.is_empty() {
                format!("{} waiting", lastfm.waiting)
            } else {
                lastfm.error.clone()
            };
            activities.push(("Sending plays to Last.fm".to_owned(), detail, ""));
        }
        if let update::State::Downloading { release, .. } = self.updater.state() {
            activities.push((
                "Downloading an update".to_owned(),
                release.tag_name.clone(),
                "",
            ));
        }
        activities
    }

    /// Stops what runs in the background as `App.activities` names it.
    pub fn cancel_activity(&mut self, id: &str) {
        if !self.library.cancel(id) {
            log::debug!("nothing to cancel as {id:?}");
        }
    }

    pub fn show_about(&mut self) {
        if self.about.is_none() {
            match freya_skin::about_window() {
                Ok(window) => {
                    let _ = window
                        .set_property("version", skin_state::string(env!("CARGO_PKG_VERSION")));
                    self.about = Some(window);
                }
                Err(e) => {
                    log::warn!("could not open About: {e}");
                    return;
                }
            }
        }
        if let Some(about) = &self.about {
            let _ = about.show();
        }
    }
}

/// What was logged at `level` or worse, for `App.log`.
pub(super) fn log_rows(level: log::Level) -> Vec<Value> {
    crate::log_capture::entries(level, LOG_SHOWN)
        .into_iter()
        .map(|entry| {
            Value::Struct(slint_interpreter::Struct::from_iter([
                ("time".to_owned(), skin_state::string(&entry.time)),
                (
                    "level".to_owned(),
                    skin_state::string(level_name(entry.level)),
                ),
                ("message".to_owned(), skin_state::string(&entry.message)),
            ]))
        })
        .collect()
}

/// How many entries of the log the Activity page shows at most.
pub(crate) const LOG_SHOWN: usize = 1_000;

pub(super) fn level_name(level: log::Level) -> &'static str {
    match level {
        log::Level::Error => "error",
        log::Level::Warn => "warning",
        log::Level::Info => "info",
        log::Level::Debug | log::Level::Trace => "debug",
    }
}

pub(super) fn level_of(name: &str) -> Option<log::Level> {
    Some(match name {
        "error" => log::Level::Error,
        "warning" => log::Level::Warn,
        "info" => log::Level::Info,
        "debug" => log::Level::Debug,
        _ => return None,
    })
}
