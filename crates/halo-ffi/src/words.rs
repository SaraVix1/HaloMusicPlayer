//! The fixed texts of the phone's screens, and the choices they offer. Kotlin
//! asks for them once and holds none itself (`scripts/check-kotlin-texts.py`).
//! A text that depends on something comes with that screen's data instead.

use halo_backend::looks::Mode;

use crate::playlists::Shown;
use crate::screens::Kind;

macro_rules! texts {
    ($all:ident, $get:ident, $($name:ident: $text:expr,)*) => {
        #[derive(uniffi::Record)]
        pub struct $all { $(pub $name: String,)* }

        #[uniffi::export]
        pub fn $get() -> $all {
            $all { $($name: $text.into(),)* }
        }

        // (Android can't load a class made from more: the app would crash at the start.)
        const _: () = assert!([$(stringify!($name)),*].len() <= 254, "too many texts in one record: start another");
    };
}

texts! {
    Texts, texts,

    // Everywhere
    back: "Back",
    cancel: "Cancel",
    save: "Save",
    delete: "Delete",
    on: "On",
    off: "Off",
    chosen: "Chosen",
    play: "Play",
    pause: "Pause",
    next: "Next",
    previous: "Previous",
    shuffle: "Shuffle",
    see_all: "See all",
    more: "More",

    // Home
    shuffle_all: "Shuffle all",
    shuffle_all_songs: "Shuffle all songs",
    most_played: "Most played",
    playing_now: "Playing now",
    resume_music: "Resume music",
    look_again: "Look again",

    // Library
    library: "Library",
    close_search: "Close search",
    now_playing: "Now playing",
    show_playing: "Show the song that is playing",
    jump: "Jump to a place in the list",
    library_tabs: "Library tabs",
    library_tabs_about: "Show, hide and reorder them",
    library_tabs_help: "Turn off the tabs you don’t use. Drag the handle on the right to change the order.",
    songs_in_folder: "Songs in this folder",
    add: "Add",
    never_ask: "Never ask about this folder",
    getting_song: "Getting the song…",

    // A composer's photo
    composer: "Composer",
    change_photo: "Change photo",
    change_photo_about: "Your choice stays, and Halo no longer looks for another.",
    looking_for_photos: "Looking for photos…",
    no_photo: "No photo",

    // Settings, Library
    library_about: "Music folders, new songs, composer photos",
    music_folders: "Music folders",
    music_folders_about: "Halo looks for songs in these folders each time you open it.",
    folder_view: "Folder view",
    remove_folder_question: "Remove this folder?",
    remove_folder_warning: "Its songs leave Halo. The files stay on your phone.",
    remove: "Remove",
    clean_up: "Clean up",
    missing_about: "Hidden, as their files or folders are gone. They come back if the files do, and are removed after 30 days.",
    clean_up_question: "Remove missing songs?",
    clean_up_warning: "Halo forgets their play counts and stars. Songs in “Up next” or a playlist are kept.",
    read_again: "Read all tags again",
    read_again_about: "For when another app changed them",
    composer_photos: "Composer photos",
    composer_photos_about: "From MusicBrainz, Wikidata and Deezer, when a composer is shown. Only the name is sent.",
    separators: "Between several names",
    separators_label: "Characters",
    separators_help: "A tag like “A; B & C” holds several artists, composers or genres. These characters separate them. Halo then reads all tags again.",
    sort_by: "Sort by",

    // Search
    search_label: "Search your music",
    search_hint: "Songs, albums, artists, playlists",
    clear: "Clear",
    recent_searches: "Recent searches",
    top_result: "Top result",
    nothing_found: "Nothing found",
    nothing_found_about: "Check the spelling, or try fewer words.",

    // Now playing, up next
    open_player: "Open now playing",
    close_player: "Close now playing",
    album: "Album",
    song_position: "Song position",
    repeat: "Repeat",
    up_next: "Up next",
    no_up_next: "Nothing up next",
    no_up_next_about: "Add songs from their menu, with Play next or Add to queue.",
    move_up: "Move up",
    move_down: "Move down",

    // A song's menu
    play_now: "Play now",
    play_next: "Play next",
    add_to_queue: "Add to queue",
    go_to_album: "Go to album",
    go_to_artist: "Go to artist",
    playlist: "Playlist",
    remove_from_playlist: "Remove from this playlist",

    // Several songs picked
    select: "Select",
    select_all: "Select all",
    stop_selecting: "Stop selecting",
    queue: "Queue",
    rate_all: "Stars for all of them",
    remove_several_about: "They leave this playlist. The songs stay in your library.",

    // Edit tags
    edit_tags: "Edit tags",
    reading_tags: "Reading tags…",
    undo: "Undo",
    cover: "Cover",
    change_cover: "Change cover",
    keep_cover: "Keep the old cover",
    pick_picture: "Picture from this phone",
    find_cover: "Search online",
    link_cover: "From a web address",
    link_label: "Web address of a picture",
    load: "Load",
    own_cover: "The song’s own cover",
    crop_cover: "Crop the cover",
    crop_photo: "Crop the photo",
    crop_about: "Move the picture, or pinch to zoom.",
    use_part: "Use this part",
    use_all: "Full picture",
    zoom_in: "Zoom in",
    zoom_out: "Zoom out",
    no_picture: "This isn’t a picture Halo can read.",
    loading_picture: "Loading the picture…",
    looking_for_covers: "Looking for covers…",
    artist: "Artist",

    // Settings, Covers
    covers: "Covers",
    covers_about: "Shrink those larger than needed",
    shrink: "Shrink",
    restore_covers: "Restore original covers",
    restore_covers_question: "Restore original covers?",
    restore_covers_warning: "This puts the original covers back into your files. Halo won’t shrink those again.",
    restore: "Restore",

    // Playlists
    playlists: "Playlists",
    add_to_playlist: "Add to playlist",
    new_list: "New",
    new_playlist: "New playlist",
    new_smart_playlist: "New smart playlist",
    create: "Create",
    playlist_name: "Playlist name",
    rename_playlist: "Rename playlist",
    smart_update: "Smart playlists update themselves",

    // The rule editor
    edit_rules: "Edit rules",
    songs_must_match: "Songs must match",
    no_rules: "Without rules, every song is in.",
    add_rule: "Add rule",
    remove_rule: "Remove rule",
    rule_field: "What to look at",
    rule_compare: "How to compare",
    rule_value: "Value",
    sort_direction: "Order",
    limit: "Limit",
    limit_hint: "No limit",
    pick_day: "Pick a day",
    discard: "Discard",
    discard_question: "Discard your changes?",
    keep_editing: "Keep editing",

    // Lyrics
    lyrics: "Lyrics",
    search_lyrics: "Search other lyrics",
    edit_lyrics: "Edit lyrics",
    edit_lyrics_hint: "Paste or write the lyrics here. Lines that start with a time, like [01:23.45], follow the song.",
    synced: "Synced",
    song_title: "Title",
    song_artist: "Artist",
    song_album: "Album (optional)",
    search: "Search",
    use_this: "Use this",
    lyric_settings: "Open Settings, Lyrics",
    try_again: "Try again",

    // Sound
    sound: "Sound",
    sound_about: "Bass, treble, equalizer, crossfade",
    book_sound_about: "Voice clarity, equalizer, stereo width",
    bass: "Bass",
    treble: "Treble",
    clarity: "Voice clarity",
    clarity_about: "Less rumble, clearer words",
    compare: "Hold to hear the original",
    comparing: "Original sound",
    equalizer: "Equalizer",
    save_preset: "Save as preset",
    delete_preset: "Delete preset",
    preset_name: "Preset name",
    reset: "Reset",
    stereo_width: "Stereo width",
    crossfade: "Crossfade",
    dynamic: "Dynamic equalizer",
    dynamic_about: "Eases off in loud passages, so boosts stay clean",
    output_profile: "Profile for this output",

    // Sleep timer
    sleep_timer: "Sleep timer",
    end_of_song: "At the end of this song",
    end_of_chapter: "At the end of this chapter",
    fade_out: "Fade out",
    fade_out_about: "Get quieter before stopping",

    // Details
    details: "Details",
    details_tags: "Tags",
    details_file: "File",

    // Last.fm
    lastfm: "Last.fm",
    lastfm_about: "Keep a list of the songs you play",
    connect: "Connect",
    open_again: "Open again",
    log_out: "Log out",
    love: "Love on Last.fm",
    no_browser: "There is no browser to open Last.fm with.",

    // Settings
    settings: "Settings",
    reset_stats: "Reset statistics",
    reset_stats_about: "Plays, skips, last played and stars",
    reset_stats_question: "Reset statistics?",
    reset_stats_warning: "This clears play counts, skip counts, last played dates and star ratings for every song. It can’t be undone.",
    appearance: "Appearance",
    appearance_about: "Look, dark mode, colours",
    lyrics_about: "Where Halo looks for them",
    new_songs: "Look for new songs",
    new_songs_about: "In your music folders",
    updates: "Updates",
    check_now: "Check now",
    auto_check: "Look for updates by itself",
    auto_check_about: "Once a day, when you open Halo. Nothing about you is sent, and nothing is installed before you say so.",
    whats_new: "What's new",
    skip_version: "Not this version",
    allow_install: "Let Halo update itself",
    allow_install_about: "Android asks for this once. On the next page, turn on \"Allow from this source\", then come back.",
    go_on: "Continue",
    version: concat!("Halo Music ", env!("CARGO_PKG_VERSION")),
    what_is_sent: "What is sent",
    what_is_sent_about: "Only while the lyrics are open and the song has none: its title, album, artist names (never composers) and length. Lyrics in the song’s tags or in a .lrc file beside it are used first.",

    // Settings, Appearance
    automatic_look: "Choose the look automatically",
    automatic_look_about: "Fits your phone’s own style",
    material: "Material 3",
    modern: "Modern",
    cover_colors: "Colours from the cover",
    cover_colors_about: "Follows the song that plays",
    wallpaper_colors: "Colours from the wallpaper",
    wallpaper_colors_about: "When the cover has none",
    pure_black: "Pure black",
    pure_black_about: "Saves power on OLED screens",

    // The first start
    welcome: "Find the music on this phone",
    welcome_about: "Halo Music needs Android’s permission to see your songs. They stay on your phone.",
    allow: "Allow and find my music",
}

texts! {
    BookTexts, book_texts,

    // Halo Books
    books: "Audiobooks",
    books_about: "An app of their own, Halo Books, with its own icon",
    books_on_about: "Halo Books is on this phone. Its icon is in the list of your apps.",
    open_books: "Open Halo Books",
    offer_books: "There are audiobooks among your songs",
    offer_books_about: "Halo Books keeps them apart from your music, with chapters, speed and bookmarks. You can turn it off in Settings.",
    turn_on: "Turn on",
    not_now: "Not now",
    your_books: "Your books",
    continue_book: "Continue listening",
    no_books: "No audiobooks yet",
    no_books_about: "Copy books to the Audiobooks folder of this phone, or choose their folder in the settings. Files named .m4b and songs with the genre Audiobook are found by themselves.",
    book_settings: "Halo Books settings",
    search_books: "Search your books",
    search_books_hint: "Title, author, narrator, series",
    audiobook: "Audiobook",
    resume: "Resume",
    done: "Done",
    open_book: "Open the book",
    previous_chapter: "Previous chapter",
    next_chapter: "Next chapter",
    chapter_position: "Chapter position",
    chapters: "Chapters",
    bookmarks: "Bookmarks",
    add_bookmark: "Add bookmark",
    no_bookmarks: "No bookmarks yet",
    no_bookmarks_about: "Add one with the bookmark at the top, to come back to this place.",
    mark_unplayed: "Mark as unplayed",
    unplayed_question: "Mark as unplayed?",
    unplayed_warning: "Halo forgets how far you are in this book. Your bookmarks stay.",
    speed: "Speed",
    slower: "Slower",
    faster: "Faster",
    normal_speed: "Normal speed",
    show_more: "More",
    show_less: "Less",
    book_folders: "Audiobook folders",
    book_folders_about: "Everything in these folders is an audiobook, and stays out of your music.",
    add_folder: "Add folder",
    choose_folder: "Choose a folder",
    no_folders: "No other folder on this phone has songs in it.",
    skip_back: "Skip back",
    skip_forward: "Skip forward",
    rewind: "Rewind when you go on",
    first_speed: "Speed of a new book",
}

/// The pages of the bar at the bottom.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Enum)]
pub enum MainPage {
    Home,
    Library,
    Playlists,
    Search,
}

#[derive(uniffi::Record)]
pub struct PageChoice {
    pub page: MainPage,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct KindChoice {
    /// `None`: everything.
    pub only: Option<Kind>,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct ShownChoice {
    pub shown: Shown,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct ModeChoice {
    pub mode: Mode,
    pub name: String,
}

#[derive(uniffi::Record)]
pub struct SleepChoice {
    pub minutes: u32,
    /// "30"
    pub number: String,
    pub unit: String,
}

#[derive(uniffi::Record)]
pub struct Choices {
    pub pages: Vec<PageChoice>,
    pub search: Vec<KindChoice>,
    pub playlists: Vec<ShownChoice>,
    pub modes: Vec<ModeChoice>,
    /// One name for each star that can be tapped.
    pub stars: Vec<String>,
    /// The sleep timer's, in minutes.
    pub sleep: Vec<SleepChoice>,
    /// Which of them is offered first.
    pub sleep_first: u32,
    /// Search once nothing was typed for this long.
    pub typing_pause_ms: u32,
}

#[uniffi::export]
pub fn choices() -> Choices {
    let page = |page, name: &str| PageChoice { page, name: name.into() };
    let kind = |only, name: &str| KindChoice { only, name: name.into() };
    let shown = |shown, name: &str| ShownChoice { shown, name: name.into() };
    let mode = |mode, name: &str| ModeChoice { mode, name: name.into() };
    Choices {
        pages: vec![
            page(MainPage::Home, "Home"),
            page(MainPage::Library, "Library"),
            page(MainPage::Playlists, "Playlists"),
            page(MainPage::Search, "Search"),
        ],
        search: vec![
            kind(None, "All"),
            kind(Some(Kind::Songs), "Songs"),
            kind(Some(Kind::Albums), "Albums"),
            kind(Some(Kind::Artists), "Artists"),
            kind(Some(Kind::Playlists), "Playlists"),
        ],
        playlists: vec![shown(Shown::All, "All"), shown(Shown::Manual, "Manual"), shown(Shown::Smart, "Smart")],
        modes: vec![mode(Mode::System, "System"), mode(Mode::Light, "Light"), mode(Mode::Dark, "Dark")],
        stars: (1..=5).map(|n| crate::screens::plural(n, "star", "stars")).collect(),
        sleep: [5, 10, 15, 30, 45, 60].map(|m: u32| SleepChoice { minutes: m, number: m.to_string(), unit: "min".into() }).into(),
        sleep_first: 3,
        typing_pause_ms: 150,
    }
}
