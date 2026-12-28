//! What a client can ask of the library ([`LibraryApi`]) and of the server that keeps it
//! ([`ServerControl`]).

use std::path::Path;
use std::sync::mpsc::Receiver;

use crate::ServiceEvent;

/// Why the library could not do what it was asked.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ApiError(pub String);

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ApiError {}

pub type ApiResult<T> = Result<T, ApiError>;

/// Calls `$then!` with what is in the braces and every call of [`LibraryData`]: each as the
/// library's own method of the name takes it. The one list the trait, and what serves and
/// calls it, are made from.
#[macro_export]
macro_rules! with_library_data {
    ($then:ident { $($pre:tt)* }) => {
        $then! {
            $($pre)*
            /// Totals of the whole library.
            fn stats() -> $crate::Stats;
            fn artists() -> Vec<$crate::Artist>;
            fn artists_by(order: $crate::ArtistOrder) -> Vec<$crate::Artist>;
            /// The albums of `artist`, every album when none.
            fn albums(artist: Option<&str>) -> Vec<$crate::Album>;
            fn albums_by(order: $crate::AlbumOrder) -> Vec<$crate::Album>;
            fn all_albums() -> Vec<$crate::Album>;
            /// What kind of release each album of `artist` is, by the album's title: as its
            /// tags say, else MusicBrainz. Albums neither says anything of are left out.
            fn album_kinds(artist: Option<&str>) -> Vec<(Option<String>, $crate::AlbumKind)>;
            /// The track of the file at `path` that starts at `start`.
            fn track_at(path: &::std::path::Path, start: ::std::time::Duration) -> Option<$crate::Track>;
            fn album_tracks(artist: Option<&str>, album: Option<&str>) -> Vec<$crate::Track>;
            fn artist_tracks(artist: Option<&str>) -> Vec<$crate::Track>;
            /// Whether the file at `path` is one of the library's tracks.
            fn knows_file(path: &::std::path::Path) -> bool;
            /// The library's tracks of the files and folders at `paths`, as the server calls them:
            /// a file's, and every track under a folder, by path. What is not the library's is
            /// left out.
            fn tracks_under(paths: &[::std::path::PathBuf]) -> Vec<$crate::Track>;
            fn genres() -> Vec<$crate::Genre>;
            fn genre_albums(genre: Option<&str>) -> Vec<$crate::Album>;
            fn genre_tracks(genre: Option<&str>) -> Vec<$crate::Track>;
            fn all_tracks() -> Vec<$crate::Track>;
            fn recently_added(limit: usize) -> Vec<$crate::Album>;
            fn recently_played(limit: usize) -> Vec<$crate::Played>;
            fn most_played(limit: usize) -> Vec<$crate::Played>;
            /// The albums played most often, their tracks' plays together; equally often played
            /// ones by when they were played last. At most `limit`.
            fn most_played_albums(limit: usize) -> Vec<$crate::AlbumPlayed>;
            /// The playlists played from most often. At most `limit`.
            fn most_played_playlists(limit: usize) -> Vec<$crate::PlaylistPlayed>;
            /// The library's tracks played since `since`, the latest first, each time, with
            /// the playlist they were played from. At most `limit`.
            fn history(since: ::std::time::SystemTime, limit: usize) -> Vec<$crate::PlayedAt>;
            /// The radio stations listened to since `since`, the latest first.
            fn station_history(
                since: ::std::time::SystemTime,
                limit: usize,
            ) -> Vec<$crate::StationPlayed>;
            /// The albums that came into the library since `since`, the newest first.
            fn albums_added(since: ::std::time::SystemTime, limit: usize) -> Vec<$crate::AlbumAdded>;
            fn search(text: &str, limit: usize) -> Vec<$crate::Track>;
            /// How often each of an album's tracks was played, by its file and start.
            fn album_plays(
                artist: Option<&str>,
                album: Option<&str>,
            ) -> Vec<((::std::path::PathBuf, Option<::std::time::Duration>), u32)>;
            /// Each album's cover, by the album's key: the one the user chose, else as the last
            /// scan made it.
            fn album_covers() -> ::std::collections::HashMap<String, $crate::AlbumCover>;
            /// Keeps the picture `cover` as the cover chosen for the album `key`, with `color`
            /// for its page; none goes back to the music's, or the internet's.
            fn set_chosen_album_cover(key: &str, cover: Option<&str>, color: Option<[u8; 3]>) -> ();
            fn artist_mbid(artist: Option<&str>) -> Option<String>;
            fn artist_summary(artist: Option<&str>, genres: usize) -> $crate::ArtistSummary;
            fn artist_popular(artist: Option<&str>, limit: usize) -> Vec<$crate::Played>;
            fn genre_popular(genre: &str, limit: usize) -> Vec<$crate::Played>;
            fn artist_edit(artist: &str) -> $crate::ArtistEdit;
            fn artist_edits() -> ::std::collections::HashMap<String, $crate::ArtistEdit>;
            fn set_artist_edit(artist: &str, edit: &$crate::ArtistEdit) -> ();
            fn set_album_favorite(
                artist: Option<&str>,
                album: Option<&str>,
                favorite: bool,
                at: ::std::time::SystemTime,
            ) -> ();
            /// Each favourite album, and when it was made one.
            fn album_favorites() -> Vec<($crate::AlbumKey, ::std::time::SystemTime)>;
            fn set_artist_favorite(artist: &str, favorite: bool, at: ::std::time::SystemTime) -> ();
            fn artist_favorites() -> ::std::collections::HashMap<String, ::std::time::SystemTime>;
            fn set_playlist_favorite(playlist: &str, favorite: bool, at: ::std::time::SystemTime) -> ();
            fn playlist_favorites() -> ::std::collections::HashMap<String, ::std::time::SystemTime>;
            fn genre_infos() -> ::std::collections::HashMap<String, $crate::GenreInfo>;
            fn set_genre_info(genre: &str, info: &$crate::GenreInfo) -> ();
            fn genre_article(genre: &str) -> Option<$crate::Asked<Option<$crate::GenreArticle>>>;
            fn match_album(album: &$crate::AlbumMatch) -> ();
            fn unmatch_album(album_artist: &str, album: &str) -> ();
            fn album_match(artist: &str, album: &str) -> Option<$crate::AlbumMatch>;
            fn artist_picture(artist: &str, kind: $crate::PictureKind) -> Option<$crate::PictureRow>;
            /// Each artist's picture of `kind`, by the artist.
            fn artist_pictures(kind: $crate::PictureKind) -> ::std::collections::HashMap<String, String>;
            fn set_artist_picture(
                artist: &str,
                kind: $crate::PictureKind,
                source: &str,
                picture: Option<&str>,
                asked: ::std::time::SystemTime,
            ) -> ();
            fn forget_artist_picture(artist: &str, kind: $crate::PictureKind) -> ();
            fn searched_artist_id(artist: &str) -> Option<$crate::Asked<Option<String>>>;
            fn artist_text(artist: &str) -> Option<$crate::Asked<$crate::ArtistText>>;
            fn artist_article(artist: &str) -> Option<(String, $crate::Asked<Option<$crate::Article>>)>;
            fn forget_artist_text(artist: &str) -> ();
            fn playlist_info(playlist: &str) -> $crate::PlaylistInfo;
            fn set_playlist_info(playlist: &str, info: &$crate::PlaylistInfo) -> ();
            /// When each of a playlist's tracks was added to it.
            fn playlist_added(playlist: &str) -> Vec<($crate::PlaylistTrack, ::std::time::SystemTime)>;
            fn note_playlist_added(playlist: &str, tracks: &[$crate::PlaylistTrack], at: ::std::time::SystemTime) -> ();
        }
    };
}

/// Every call of [`ServerControl`]: what the server is asked to do, beyond the library.
macro_rules! with_server_control {
    ($then:ident { $($pre:tt)* }) => {
        $then! {
            $($pre)*
            /// How the server keeps the library, as the user set it.
            fn settings() -> $crate::ServerSettings;
            /// Keeps `settings` and works by them from now on: a service newly allowed is
            /// asked what artists lack.
            fn set_settings(settings: &$crate::ServerSettings) -> ();
            /// Brings the library in line with its folders.
            fn rescan() -> ();
            /// Reads every file again and makes every cover again.
            fn rescan_files() -> ();
            /// Looks through `folders`, within the library's, only.
            fn scan_only(folders: &[::std::path::PathBuf]) -> ();
            fn stop_scan() -> ();
            /// Asks the internet what `artists` lack, every artist when none, once no scan runs.
            fn fetch(artists: Option<&[String]>) -> ();
            /// Notes that the track at `path` was played at `at`; whether it is in the library
            /// yet, as a scan may be writing.
            fn record_play(
                path: &::std::path::Path,
                part: Option<$crate::Part>,
                at: ::std::time::SystemTime,
            ) -> bool;
            /// As `record_play`, noting the playlist it was played from.
            fn record_play_from(
                path: &::std::path::Path,
                part: Option<$crate::Part>,
                at: ::std::time::SystemTime,
                playlist: Option<&str>,
            ) -> bool;
            /// Notes that the radio station `name`, at `url`, was listened to at `at`.
            fn record_station(name: &str, url: &str, at: ::std::time::SystemTime) -> ();
            /// Writes the plays noted, whether a scan runs or not.
            fn save() -> ();
            fn is_scanning() -> bool;
            /// The user's playlists, by name.
            fn playlists() -> Vec<$crate::SavedPlaylist>;
            /// Keeps the playlist `name` with `entries`, made or written anew.
            fn save_playlist(name: &str, entries: &[$crate::PlaylistEntry]) -> ();
            /// Names the playlist `from` `to`, with what the library keeps of it.
            fn rename_saved_playlist(from: &str, to: &str) -> ();
            /// Takes the playlist `name` away, with what the library keeps of it.
            fn delete_playlist(name: &str) -> ();
            /// The internet radio stations the server keeps, in order.
            fn stations() -> Vec<$crate::RadioStation>;
            /// Keeps `stations`, in order, in place of those kept.
            fn save_stations(stations: &[$crate::RadioStation]) -> ();
            /// How the radio directory is.
            fn radio_directory() -> $crate::RadioDirectoryStatus;
            /// The directory's tags, each with how many stations have it.
            fn radio_tags() -> Vec<$crate::RadioTag>;
            /// The directory's stations `query` finds.
            fn radio_search(query: &$crate::RadioQuery) -> $crate::RadioResults;
            /// The directory's first page: the stations Freya picked, and a few tags' best.
            fn radio_shelves() -> Vec<$crate::RadioShelf>;
            /// Notes that the directory's station `id` was played, so Radio Browser counts it.
            fn radio_played(id: &str) -> ();
            /// The folders in `folder` on the server, or where to start looking when none.
            fn server_folders(folder: Option<&::std::path::Path>) -> $crate::FolderListing;
            /// About how many bytes a backup of the server reads, before it is compressed.
            fn backup_size() -> u64;
            /// Backs up everything the server keeps into a new file in `folder`, on the server's
            /// computer, sealed under `password` when one is given; told as it goes in
            /// [`ServiceEvent::Backup`](crate::ServiceEvent::Backup) and by `backup_status`.
            fn start_backup(folder: &::std::path::Path, password: Option<&str>) -> ();
            fn cancel_backup() -> ();
            fn backup_status() -> $crate::BackupStatus;
            /// Restores the backup `file`, opened with `password` when it is sealed: checked,
            /// then taken in as the server starts again, what it had kept beside. Fails when it
            /// is not a backup of a Freya Server, or the password is not its.
            fn restore_backup(file: &::std::path::Path, password: Option<&str>) -> ();
            /// Exports what every user made with the library (plays, favourites, playlists,
            /// stations, and what was changed of artists, albums and genres; no account) into a
            /// new file in `folder` on the server's computer. Returns the file.
            fn export_data(folder: &::std::path::Path) -> ::std::path::PathBuf;
            /// Takes in another server's export `file`: adds, never removes, and says what it
            /// took and what found no track here.
            fn import_data(file: &::std::path::Path) -> $crate::ImportSummary;
            /// The last `lines` the server logged, the newest last: for an admin's Activity page.
            fn server_log(lines: usize) -> Vec<$crate::LogLine>;
            /// How scrobbling to Last.fm goes.
            fn lastfm_status() -> $crate::LastFmStatus;
            /// Starts connecting the user's Last.fm account: the page, for the user's browser,
            /// where they let Freya scrobble for them. The server waits for them to.
            fn lastfm_connect() -> String;
            /// Stops waiting for the user to allow Freya.
            fn lastfm_cancel() -> ();
            /// Forgets the session and the plays waiting.
            fn lastfm_disconnect() -> ();
            fn lastfm_now_playing(track: &$crate::LastFmTrack) -> ();
            /// Keeps the play, and sends it once Last.fm can be reached.
            fn lastfm_scrobble(scrobble: &$crate::Scrobble) -> ();
        }
    };
}

/// A trait of calls, the dispatch that answers them, and a remote implementation that makes
/// them through a [`Transport`].
macro_rules! calls {
    (
        $(#[doc = $trait_doc:literal])*
        trait $trait_name:ident, $dispatch:ident, $names:ident
        $(
            $(#[doc = $doc:literal])*
            fn $name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty;
        )*
    ) => {
        $(#[doc = $trait_doc])*
        pub trait $trait_name: Send + Sync {
            $(
                $(#[doc = $doc])*
                fn $name(&self, $($arg: $ty),*) -> ApiResult<$ret>;
            )*
        }

        /// The names of the calls, as they go over the network.
        pub const $names: &[&str] = &[$(stringify!($name)),*];

        /// Answers the call of `method` with `args`, as [`Remote`] sent them, from `api`: its
        /// answer as JSON, read and written straight from and to the types. `None` when there
        /// is no such call, and an error outside when the arguments could not be read.
        pub fn $dispatch(
            api: &dyn $trait_name,
            method: &str,
            args: &[u8],
        ) -> Option<Result<ApiResult<Vec<u8>>, ApiError>> {
            match method {
                $(
                    stringify!($name) => Some((|| {
                        let ($($arg,)*): ($(<$ty as WireArg<'_>>::Owned,)*) =
                            serde_json::from_slice(args).map_err(wire_error)?;
                        Ok(api
                            .$name($(<$ty as WireArg<'_>>::lend(&$arg)),*)
                            .and_then(|answer| serde_json::to_vec(&answer).map_err(wire_error)))
                    })()),
                )*
                _ => None,
            }
        }

        impl<T: Transport> $trait_name for Remote<T> {
            $(
                fn $name(&self, $($arg: $ty),*) -> ApiResult<$ret> {
                    let args = serde_json::to_vec(&($($arg,)*)).map_err(wire_error)?;
                    let answer = self.0.call(stringify!($name), args)?;
                    serde_json::from_slice(&answer).map_err(wire_error)
                }
            )*
        }
    };
}

with_library_data!(calls {
    /// What the library holds, and what the user changes in it.
    trait LibraryData, dispatch_data, LIBRARY_DATA_CALLS
});

with_server_control!(calls {
    /// What the server that keeps the library is asked to do.
    trait ServerControl, dispatch_control, SERVER_CONTROL_CALLS
});

/// What a listener may call: reading the library everyone shares, and the radio stations, to
/// play them. Plays, favourites, playlists and Last.fm are kept for one user yet, the owner,
/// so a listener neither reads nor changes them until each user has their own; nor the
/// server's settings, which hold the admin's own keys. A call not named here is the admin's alone, so one added
/// later is too until it is named.
pub const LISTENER_CALLS: &[&str] = &[
    "stats",
    "artists",
    "artists_by",
    "albums",
    "albums_by",
    "all_albums",
    "album_kinds",
    "track_at",
    "album_tracks",
    "artist_tracks",
    "knows_file",
    "tracks_under",
    "genres",
    "genre_albums",
    "genre_tracks",
    "all_tracks",
    "recently_added",
    "albums_added",
    "search",
    "album_covers",
    "artist_mbid",
    "artist_summary",
    "artist_edit",
    "artist_edits",
    "genre_infos",
    "genre_article",
    "album_match",
    "artist_picture",
    "artist_pictures",
    "searched_artist_id",
    "artist_text",
    "artist_article",
    "is_scanning",
    "stations",
    "radio_directory",
    "radio_tags",
    "radio_search",
    "radio_shelves",
    "radio_played",
];

/// The calls only the server's owner may make: a backup holds every user's password hash and the
/// server's key, and restoring one replaces the users, an admin among them could make themself
/// the owner by it.
pub const OWNER_CALLS: &[&str] = &[
    "backup_size",
    "start_backup",
    "cancel_backup",
    "backup_status",
    "restore_backup",
    "export_data",
    "import_data",
];

/// The calls that only read what the library's database holds, and answer every caller the
/// same: their answers may be kept, by the server while the library's generation is the same,
/// and by a client until the server says the library changed. A call not named here is never
/// kept, and a client's own call of it may have changed the library; so one added later is
/// read anew each time until it is named.
pub const CACHED_CALLS: &[&str] = &[
    "stats",
    "artists",
    "artists_by",
    "albums",
    "albums_by",
    "all_albums",
    "album_kinds",
    "track_at",
    "album_tracks",
    "artist_tracks",
    "knows_file",
    "tracks_under",
    "genres",
    "genre_albums",
    "genre_tracks",
    "all_tracks",
    "recently_added",
    "recently_played",
    "most_played",
    "most_played_albums",
    "most_played_playlists",
    "history",
    "station_history",
    "albums_added",
    "search",
    "album_plays",
    "album_covers",
    "artist_mbid",
    "artist_summary",
    "artist_popular",
    "genre_popular",
    "artist_edit",
    "artist_edits",
    "album_favorites",
    "artist_favorites",
    "playlist_favorites",
    "genre_infos",
    "genre_article",
    "album_match",
    "artist_picture",
    "artist_pictures",
    "searched_artist_id",
    "artist_text",
    "artist_article",
    "playlist_info",
    "playlist_added",
];

/// How an argument of a call goes over the network: as its owned form, which the call is lent.
pub trait WireArg<'a> {
    type Owned: serde::Serialize + serde::de::DeserializeOwned;
    fn lend(owned: &'a Self::Owned) -> Self;
}

macro_rules! copied_args {
    ($($t:ty),*) => {$(
        impl<'a> WireArg<'a> for $t {
            type Owned = $t;
            fn lend(owned: &'a $t) -> Self {
                *owned
            }
        }
    )*};
}

copied_args!(
    usize,
    u32,
    bool,
    Option<[u8; 3]>,
    std::time::SystemTime,
    std::time::Duration,
    crate::PictureKind,
    crate::ArtistOrder,
    crate::AlbumOrder
);

macro_rules! lent_args {
    ($($t:ty),*) => {$(
        impl<'a> WireArg<'a> for &'a $t {
            type Owned = $t;
            fn lend(owned: &'a $t) -> Self {
                owned
            }
        }
    )*};
}

lent_args!(
    crate::LastFmTrack,
    crate::Scrobble,
    crate::ServerSettings,
    crate::ArtistEdit,
    crate::GenreInfo,
    crate::AlbumMatch,
    crate::PlaylistInfo,
    crate::RadioQuery
);

impl<'a> WireArg<'a> for &'a str {
    type Owned = String;
    fn lend(owned: &'a String) -> Self {
        owned
    }
}

impl<'a> WireArg<'a> for Option<&'a str> {
    type Owned = Option<String>;
    fn lend(owned: &'a Option<String>) -> Self {
        owned.as_deref()
    }
}

impl<'a> WireArg<'a> for Option<&'a Path> {
    type Owned = Option<std::path::PathBuf>;
    fn lend(owned: &'a Option<std::path::PathBuf>) -> Self {
        owned.as_deref()
    }
}

impl<'a> WireArg<'a> for &'a Path {
    type Owned = std::path::PathBuf;
    fn lend(owned: &'a std::path::PathBuf) -> Self {
        owned
    }
}

impl<'a> WireArg<'a> for &'a [std::path::PathBuf] {
    type Owned = Vec<std::path::PathBuf>;
    fn lend(owned: &'a Vec<std::path::PathBuf>) -> Self {
        owned
    }
}

impl<'a> WireArg<'a> for Option<&'a [String]> {
    type Owned = Option<Vec<String>>;
    fn lend(owned: &'a Option<Vec<String>>) -> Self {
        owned.as_deref()
    }
}

impl<'a> WireArg<'a> for Option<crate::Part> {
    type Owned = Option<crate::Part>;
    fn lend(owned: &'a Option<crate::Part>) -> Self {
        *owned
    }
}

impl<'a> WireArg<'a> for &'a [crate::PlaylistEntry] {
    type Owned = Vec<crate::PlaylistEntry>;
    fn lend(owned: &'a Vec<crate::PlaylistEntry>) -> Self {
        owned
    }
}

impl<'a> WireArg<'a> for &'a [crate::PlaylistTrack] {
    type Owned = Vec<crate::PlaylistTrack>;
    fn lend(owned: &'a Vec<crate::PlaylistTrack>) -> Self {
        owned
    }
}

impl<'a> WireArg<'a> for &'a [crate::RadioStation] {
    type Owned = Vec<crate::RadioStation>;
    fn lend(owned: &'a Vec<crate::RadioStation>) -> Self {
        owned
    }
}

fn wire_error(e: impl std::fmt::Display) -> ApiError {
    ApiError(format!("could not read what was sent: {e}"))
}

/// What carries a call to a library elsewhere and brings back its answer.
pub trait Transport: Send + Sync {
    /// The answer to the call of `method` with `args`, both as JSON, read into its own type by
    /// the caller: never into a tree of values, many times its size.
    fn call(&self, method: &str, args: Vec<u8>) -> ApiResult<Vec<u8>>;
    /// The picture kept as `checksum`.
    fn picture(&self, checksum: &str) -> ApiResult<Option<Vec<u8>>>;
    /// Keeps the picture in `bytes`, at most `largest` wide or high when given: its checksum.
    fn keep_picture(&self, bytes: &[u8], largest: Option<u32>) -> ApiResult<String>;
    fn album_art(&self, track: &Path, largest: u32) -> ApiResult<Option<Vec<u8>>>;
    /// The picture kept as `checksum`, small, as [`LibraryPictures::small_picture`].
    fn small_picture(&self, _checksum: &str) -> ApiResult<Option<Vec<u8>>> {
        Ok(None)
    }
    /// The pictures kept as `checksums`, small, at once.
    fn small_pictures(&self, checksums: &[String]) -> ApiResult<Vec<Option<Vec<u8>>>> {
        checksums.iter().map(|c| self.small_picture(c)).collect()
    }
    /// What happens at the server from now on, as it happens.
    fn events(&self) -> ApiResult<Receiver<ServiceEvent>>;
    /// Asks for the answers to `calls` all at once, as [`LibraryApi::prefetch`].
    fn prefetch(&self, _calls: &[(&str, Vec<u8>)]) {}
    /// Whether every call in `calls` already has a current cached answer in memory.
    fn all_cached(&self, _calls: &[(&str, Vec<u8>)]) -> bool {
        false
    }
}

/// The most calls asked for at once.
pub const MOST_AT_ONCE: usize = 256;

impl<T: Transport> ServerEvents for Remote<T> {
    fn events(&self) -> ApiResult<Receiver<ServiceEvent>> {
        self.0.events()
    }
}

impl<T: Transport> LibraryPictures for Remote<T> {
    fn picture(&self, checksum: &str) -> ApiResult<Option<Vec<u8>>> {
        self.0.picture(checksum)
    }

    fn put_picture(&self, bytes: &[u8]) -> ApiResult<String> {
        self.0.keep_picture(bytes, None)
    }

    fn take_picture(&self, bytes: &[u8], largest: u32) -> ApiResult<String> {
        self.0.keep_picture(bytes, Some(largest))
    }

    fn album_art(&self, track: &Path, largest: u32) -> ApiResult<Option<Vec<u8>>> {
        self.0.album_art(track, largest)
    }

    fn small_picture(&self, checksum: &str) -> ApiResult<Option<Vec<u8>>> {
        self.0.small_picture(checksum)
    }

    fn small_pictures(&self, checksums: &[String]) -> ApiResult<Vec<Option<Vec<u8>>>> {
        self.0.small_pictures(checksums)
    }
}

/// Whether `checksum` names a picture as Freya names them: 64 hex digits, its SHA-256. Nothing
/// else is looked up, so no name leads out of the pictures' folder.
pub fn is_checksum(checksum: &str) -> bool {
    checksum.len() == 64 && checksum.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Where the API is served, under the server's address.
/// Where the API lives on the server's HTTP interface.
pub const API_PATH: &str = "/api/v1";

/// The wire protocol spoken by this build of Freya and Freya Server.
///
/// Only bump when making an incompatible wire change (removing or renaming an existing field or
/// RPC method, or changing an existing field's type or RPC argument arity). Purely additive
/// changes — new optional fields with `#[serde(default)]`, new RPC methods, or new capabilities —
/// stay on the same protocol version so clients and servers across releases remain compatible.
pub const PROTOCOL_VERSION: u32 = 1;

/// Oldest server protocol version this client can operate its library against.
pub const MIN_SERVER_PROTOCOL: u32 = 1;

/// Oldest client protocol version this server accepts.
pub const MIN_CLIENT_PROTOCOL: u32 = 1;

/// Capabilities advertised by Freya Server on `GET /api/v1/version`.
pub const SERVER_CAPABILITIES: &[&str] = &["server-update", "update-channels"];

/// What `GET /api/v1/version` answers.
///
/// Servers from `0.5.0` and `0.5.1` only returned `{"version": "..."}` without protocol fields;
/// those fields default to `None` / empty so clients infer protocol `1` for `0.5.x` servers and
/// stay compatible out of the box.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct ServerVersion {
    pub version: String,
    /// Wire protocol version spoken by the server; `None` on servers before `0.5.2`.
    #[serde(default)]
    pub protocol: Option<u32>,
    /// Oldest client protocol version the server accepts; `None` on servers before `0.5.2`.
    #[serde(default)]
    pub min_client_protocol: Option<u32>,
    /// Optional feature flags supported by the server.
    #[serde(default)]
    pub capabilities: Vec<String>,
}

impl ServerVersion {
    /// What this build of Freya Server answers on `GET /api/v1/version`.
    pub fn current(version: impl Into<String>) -> Self {
        Self {
            version: version.into(),
            protocol: Some(PROTOCOL_VERSION),
            min_client_protocol: Some(MIN_CLIENT_PROTOCOL),
            capabilities: SERVER_CAPABILITIES
                .iter()
                .map(|s| (*s).to_owned())
                .collect(),
        }
    }

    /// Effective wire protocol version of the server.
    ///
    /// Servers before `0.5.2` did not include `protocol` in `/version`; `0.5.x` speaks protocol 1,
    /// while `0.4.x` and earlier spoke pre-1 protocols.
    pub fn effective_protocol(&self) -> u32 {
        if let Some(p) = self.protocol {
            return p;
        }
        let mut parts = self
            .version
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0));
        let major = parts.next().unwrap_or(0);
        let minor = parts.next().unwrap_or(0);
        if major > 0 || minor >= 5 { 1 } else { 0 }
    }

    /// Effective minimum client protocol accepted by the server.
    pub fn effective_min_client_protocol(&self) -> u32 {
        self.min_client_protocol
            .unwrap_or_else(|| self.effective_protocol())
    }

    /// Whether the server advertised the named capability.
    pub fn has_capability(&self, name: &str) -> bool {
        self.capabilities.iter().any(|c| c == name)
    }
}
/// Where Freya on a computer takes the browser back after logging in, at
/// `http://127.0.0.1:{CALLBACK_PORT}/callback`, and opens a server's pages: the only place a
/// server sends a login's code.
pub const CALLBACK_PORT: u16 = 47477;

/// Where the pages a browser opens are served: `/login`, as OAuth's authorization code with
/// PKCE has it, and `/password?ticket=`.
pub const PAGES_PATH: &str = "/web";

/// A library elsewhere, called through `T`.
pub struct Remote<T>(pub T);

/// The library's pictures, and its music's covers.
pub trait LibraryPictures: Send + Sync {
    /// The picture kept as `checksum`, as it was kept.
    fn picture(&self, checksum: &str) -> ApiResult<Option<Vec<u8>>>;
    /// Keeps the picture in `bytes` as it is: its checksum.
    fn put_picture(&self, bytes: &[u8]) -> ApiResult<String>;
    /// Keeps the picture in `bytes` at most `largest` wide or high: its checksum.
    fn take_picture(&self, bytes: &[u8], largest: u32) -> ApiResult<String>;
    /// The cover of the album whose track `track` is, at most `largest` wide or high, read
    /// from the music's file or folder.
    fn album_art(&self, track: &Path, largest: u32) -> ApiResult<Option<Vec<u8>>>;
    /// The picture kept as `checksum` at most [`SMALL_PICTURE`] wide or high, as a JPEG, for
    /// a grid; none when the library makes none.
    fn small_picture(&self, _checksum: &str) -> ApiResult<Option<Vec<u8>>> {
        Ok(None)
    }
    /// The pictures kept as `checksums`, small, at once: each as [`Self::small_picture`].
    fn small_pictures(&self, checksums: &[String]) -> ApiResult<Vec<Option<Vec<u8>>>> {
        checksums.iter().map(|c| self.small_picture(c)).collect()
    }
}

/// How large a small picture is, wide or high: what a grid shows a picture in.
pub const SMALL_PICTURE: u32 = 300;
/// The most small pictures asked for at once.
pub const MOST_SMALL_AT_ONCE: usize = 64;

/// All a client can ask of the library.
pub trait LibraryApi: LibraryData + LibraryPictures {
    /// A number that changes whenever what the library holds does, when the library can tell
    /// so: a call of [`CACHED_CALLS`] asked again under the same number answers the same.
    fn generation(&self) -> Option<u64> {
        None
    }

    /// Asks for the answers to `calls` of [`CACHED_CALLS`], each a call's name and its
    /// arguments as [`args`] makes them, all at once, so the calls made next are answered
    /// without asking. A library in this process has them at hand already.
    fn prefetch(&self, _calls: &[(&str, Vec<u8>)]) {}

    /// Whether every call in `calls` already has a current cached answer in memory, so reading
    /// them requires no network round-trip.
    fn all_cached(&self, _calls: &[(&str, Vec<u8>)]) -> bool {
        true
    }
}

impl<T: Transport> LibraryApi for Remote<T> {
    fn prefetch(&self, calls: &[(&str, Vec<u8>)]) {
        self.0.prefetch(calls);
    }

    fn all_cached(&self, calls: &[(&str, Vec<u8>)]) -> bool {
        self.0.all_cached(calls)
    }
}

/// A call's arguments, a tuple of them, as they go over the network: what [`Remote`] sends for
/// the call made with them.
pub fn args(args: &impl serde::Serialize) -> Vec<u8> {
    serde_json::to_vec(args).unwrap_or_default()
}

/// What happens at the server, as it happens.
pub trait ServerEvents: Send + Sync {
    /// From now on. The first is [`ServiceEvent::Connected`], which says whether a scan runs.
    fn events(&self) -> ApiResult<Receiver<ServiceEvent>>;

    /// As [`Self::events`], returning a guard that removes the listener as soon as it is dropped
    /// so disconnected streams do not linger while the server is idle.
    fn subscribe(&self) -> ApiResult<(Receiver<ServiceEvent>, Box<dyn Send + Sync>)> {
        Ok((self.events()?, Box::new(())))
    }
}

/// All a client can ask of the server, beyond the library.
pub trait Server: ServerControl + ServerEvents {}

impl<T: ServerControl + ServerEvents> Server for T {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_is_allowed_only_calls_there_are() {
        for call in LISTENER_CALLS {
            assert!(
                LIBRARY_DATA_CALLS.contains(call) || SERVER_CONTROL_CALLS.contains(call),
                "{call} is not a call"
            );
        }
        let owners = [
            "set_settings",
            "settings",
            "rescan",
            "server_folders",
            "server_log",
            "backup_size",
            "start_backup",
            "cancel_backup",
            "backup_status",
            "restore_backup",
            "export_data",
            "import_data",
            "set_artist_edit",
            // The owner's own, until each user has theirs.
            "record_play",
            "most_played",
            "most_played_albums",
            "most_played_playlists",
            "history",
            "station_history",
            "record_play_from",
            "record_station",
            "album_favorites",
            "set_album_favorite",
            "playlists",
            "save_playlist",
            "save_stations",
            "lastfm_connect",
        ];
        for admins in owners {
            assert!(!LISTENER_CALLS.contains(&admins), "{admins}");
        }
    }

    #[test]
    fn only_what_reads_the_library_is_kept() {
        let changes = ["set_", "forget_", "match_", "unmatch_", "note_"];
        for call in LIBRARY_DATA_CALLS {
            let changing = changes.iter().any(|c| call.starts_with(c));
            assert_eq!(CACHED_CALLS.contains(call), !changing, "{call}");
        }
        for call in CACHED_CALLS {
            assert!(
                LIBRARY_DATA_CALLS.contains(call),
                "{call} is not the library's"
            );
        }
    }

    #[test]
    fn server_version_infers_protocol_for_legacy_servers_and_ignores_unknown_fields() {
        let legacy_050: ServerVersion = serde_json::from_str(r#"{"version":"0.5.0"}"#).unwrap();
        assert_eq!(legacy_050.version, "0.5.0");
        assert_eq!(legacy_050.protocol, None);
        assert_eq!(legacy_050.effective_protocol(), 1);
        assert_eq!(legacy_050.effective_min_client_protocol(), 1);

        let legacy_043: ServerVersion = serde_json::from_str(r#"{"version":"0.4.3"}"#).unwrap();
        assert_eq!(legacy_043.effective_protocol(), 0);
        assert_eq!(legacy_043.effective_min_client_protocol(), 0);

        let future: ServerVersion = serde_json::from_str(
            r#"{
                "version": "0.9.0",
                "protocol": 1,
                "min_client_protocol": 1,
                "capabilities": ["server-update", "future-feature"],
                "unseen_future_field": true
            }"#,
        )
        .unwrap();
        assert_eq!(future.effective_protocol(), 1);
        assert_eq!(future.effective_min_client_protocol(), 1);
        assert!(future.has_capability("server-update"));
        assert!(future.has_capability("future-feature"));

        let current = ServerVersion::current("0.5.2");
        let encoded = serde_json::to_string(&current).unwrap();
        let decoded: ServerVersion = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, current);
    }

    #[test]
    fn protocol_v1_golden_management_and_library_payloads_deserialize() {
        // Frozen management endpoints (/account, /server/update, /info) must remain
        // backwards- and forwards-compatible so clients can always rescue-update servers.
        let account: crate::AccountInfo = serde_json::from_str(
            r#"{
                "user": "alex",
                "role": "admin",
                "has_password": true,
                "devices": [],
                "owner": true,
                "future_field": 42
            }"#,
        )
        .unwrap();
        assert_eq!(account.user, "alex");
        assert_eq!(account.role, crate::Role::Admin);
        assert!(account.owner);

        let update: crate::ServerUpdate = serde_json::from_str(
            r#"{
                "state": "available",
                "current": "0.5.0",
                "version": "0.5.2",
                "notes": "Bug fixes",
                "progress": 0.0,
                "error": "",
                "can_install": true,
                "page": "",
                "future_field": "ignored"
            }"#,
        )
        .unwrap();
        assert_eq!(update.state, "available");
        assert_eq!(update.current, "0.5.0");
        assert!(update.can_install);

        let found: crate::ServerFound = serde_json::from_str(
            r#"{
                "name": "reid",
                "port": 47475,
                "fingerprint": "AA BB",
                "version": "0.5.0",
                "future_field": []
            }"#,
        )
        .unwrap();
        assert_eq!(found.name, "reid");
        assert_eq!(found.version, "0.5.0");

        let stats: crate::Stats = serde_json::from_str(
            r#"{
                "artists": 191,
                "albums": 412,
                "tracks": 5023,
                "duration": {"secs": 12345, "nanos": 0},
                "future_metric": 99
            }"#,
        )
        .unwrap();
        assert_eq!(stats.artists, 191);
        assert_eq!(stats.tracks, 5023);
    }
}
