use crate::model::{
    AccountInfo, Game, GameMediaItem, LibraryEntry, LibraryList, LibraryPayload, SearchFilter,
    SearchResult,
};

/// Built-in retro-handheld showcase library for offline exploration & visual testing.
pub fn demo_catalog() -> Vec<Game> {
    vec![
        Game {
            source: "igdb".into(),
            id: 1001,
            name: "Chrono Trigger".into(),
            summary: "A timeless time-traveling RPG across seven eras of history. Features Active Time Battle combos, unforgettable pixel art, and Yasunori Mitsuda's legendary soundtrack.".into(),
            cover_url: Some("demo://chrono".into()),
            platforms: vec!["SNES".into(), "Nintendo DS".into(), "PlayStation".into()],
            genres: vec!["RPG".into(), "Adventure".into()],
            developer: "Square".into(),
            publisher: "Square".into(),
            release_date: Some(794880000), // 1995
            user_rating: Some(95.0),
            critic_rating: Some(96.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1002,
            name: "Super Metroid".into(),
            summary: "Samus Aran descends into Planet Zebes to recover the last Metroid hatchling. Masterclass in atmospheric exploration, sequence breaking, and wordless storytelling.".into(),
            cover_url: Some("demo://metroid".into()),
            platforms: vec!["SNES".into()],
            genres: vec!["Action".into(), "Adventure".into(), "Platform".into()],
            developer: "Nintendo R&D1".into(),
            publisher: "Nintendo".into(),
            release_date: Some(764035200), // 1994
            user_rating: Some(94.0),
            critic_rating: Some(96.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1003,
            name: "The Legend of Zelda: The Minish Cap".into(),
            summary: "Shrink to the size of a Picori with your talking hat Ezlo and explore a lush Hyrule packed with inventive dungeons and pixel-perfect GBA charm.".into(),
            cover_url: Some("demo://minish".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["Adventure".into(), "Action".into()],
            developer: "Flagship / Capcom".into(),
            publisher: "Nintendo".into(),
            release_date: Some(1099526400), // 2004
            user_rating: Some(88.0),
            critic_rating: Some(90.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1004,
            name: "Castlevania: Aria of Sorrow".into(),
            summary: "Soma Cruz awakens inside Dracula's castle during a solar eclipse in 2035. Harvest over a hundred enemy souls to customize weapons, magic, and traversal.".into(),
            cover_url: Some("demo://aria".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["Action".into(), "RPG".into(), "Platform".into()],
            developer: "KCET".into(),
            publisher: "Konami".into(),
            release_date: Some(1052179200), // 2003
            user_rating: Some(91.0),
            critic_rating: Some(91.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1005,
            name: "Metroid Fusion".into(),
            summary: "Infected by the X parasite aboard the BSL research station, Samus is stalked by her own unstoppable doppelganger SA-X in this taut sci-fi thriller.".into(),
            cover_url: Some("demo://fusion".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["Action".into(), "Platform".into()],
            developer: "Nintendo R&D1".into(),
            publisher: "Nintendo".into(),
            release_date: Some(1037491200), // 2002
            user_rating: Some(90.0),
            critic_rating: Some(92.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1006,
            name: "EarthBound".into(),
            summary: "A quirky, heartfelt suburban RPG starring Ness and three friends battling cosmic evil with baseball bats, yo-yos, and psychic PSI powers.".into(),
            cover_url: Some("demo://earthbound".into()),
            platforms: vec!["SNES".into()],
            genres: vec!["RPG".into(), "Adventure".into()],
            developer: "Ape / HAL Laboratory".into(),
            publisher: "Nintendo".into(),
            release_date: Some(777945600), // 1994
            user_rating: Some(92.0),
            critic_rating: Some(89.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1007,
            name: "Advance Wars".into(),
            summary: "Crisp turn-based tactical warfare made for quick handheld sessions. Command Orange Star armies across colorful battlefields with unique CO powers.".into(),
            cover_url: Some("demo://advwars".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["Strategy".into(), "Tactical".into()],
            developer: "Intelligent Systems".into(),
            publisher: "Nintendo".into(),
            release_date: Some(1000080000), // 2001
            user_rating: Some(87.0),
            critic_rating: Some(92.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1008,
            name: "Final Fantasy VI".into(),
            summary: "An ensemble steampunk-fantasy epic featuring fourteen playable heroes, an unforgettable opera house setpiece, and one of gaming's greatest villains.".into(),
            cover_url: Some("demo://ff6".into()),
            platforms: vec!["SNES".into(), "Game Boy Advance".into()],
            genres: vec!["RPG".into()],
            developer: "Square".into(),
            publisher: "Square".into(),
            release_date: Some(765244800), // 1994
            user_rating: Some(93.0),
            critic_rating: Some(94.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1009,
            name: "Pokemon Emerald".into(),
            summary: "The definitive Hoenn region adventure with animated sprites, Team Aqua and Magma's clash, Rayquaza, and the legendary Battle Frontier.".into(),
            cover_url: Some("demo://emerald".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["RPG".into(), "Adventure".into()],
            developer: "Game Freak".into(),
            publisher: "Nintendo".into(),
            release_date: Some(1095292800), // 2004
            user_rating: Some(89.0),
            critic_rating: Some(84.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1010,
            name: "Golden Sun".into(),
            summary: "Harness the elemental power of Psynergy and collect Djinn across Weyard in Camelot's dazzling 32-bit portable RPG showcase.".into(),
            cover_url: Some("demo://goldensun".into()),
            platforms: vec!["Game Boy Advance".into()],
            genres: vec!["RPG".into(), "Puzzle".into()],
            developer: "Camelot".into(),
            publisher: "Nintendo".into(),
            release_date: Some(996624000), // 2001
            user_rating: Some(88.0),
            critic_rating: Some(91.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1011,
            name: "Celeste".into(),
            summary: "Help Madeline survive her inner demons on her journey to the top of Celeste Mountain in this razor-sharp precision platformer.".into(),
            cover_url: Some("demo://celeste".into()),
            platforms: vec!["PortMaster".into(), "Nintendo Switch".into(), "PC".into()],
            genres: vec!["Platform".into(), "Indie".into()],
            developer: "Maddy Makes Games".into(),
            publisher: "EXOK".into(),
            release_date: Some(1516838400), // 2018
            user_rating: Some(91.0),
            critic_rating: Some(93.0),
            ..Default::default()
        },
        Game {
            source: "igdb".into(),
            id: 1012,
            name: "Hollow Knight".into(),
            summary: "Forge your own path through Hallownest, a vast ruined kingdom of insects and heroes beneath the fading town of Dirtmouth.".into(),
            cover_url: Some("demo://hollow".into()),
            platforms: vec!["Nintendo Switch".into(), "PC".into()],
            genres: vec!["Action".into(), "Platform".into(), "Indie".into()],
            developer: "Team Cherry".into(),
            publisher: "Team Cherry".into(),
            release_date: Some(1487894400), // 2017
            user_rating: Some(93.0),
            critic_rating: Some(90.0),
            ..Default::default()
        },
    ]
}

pub fn demo_library_payload() -> LibraryPayload {
    let cat = demo_catalog();
    let entry = |idx: usize,
                 added: &str,
                 started: Option<&str>,
                 completed: Option<&str>,
                 finished: bool,
                 rating: Option<i32>,
                 review: Option<&str>| LibraryEntry {
        source: cat[idx].source.clone(),
        game_id: cat[idx].id,
        added_at: added.into(),
        started_on: started.map(str::to_string),
        completed_on: completed.map(str::to_string),
        finished,
        personal_rating: rating,
        review_text: review.map(str::to_string),
        game: Some(cat[idx].clone()),
    };

    LibraryPayload {
        account: AccountInfo {
            id: "demo-user".into(),
            email: Some("demo@rg35xxsp.local".into()),
        },
        scope: Some("write".into()),
        lists: vec![
            LibraryList {
                id: "list-bookmarked".into(),
                name: "Bookmarked".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(11, "2026-12-22T18:00:00Z", None, None, false, None, None),
                    entry(7, "2026-12-14T10:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-playing".into(),
                name: "Playing".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(
                        2,
                        "2026-12-20T18:00:00Z",
                        Some("2026-12-19"),
                        None,
                        false,
                        None,
                        None,
                    ),
                ],
            },
            LibraryList {
                id: "list-backlog".into(),
                name: "Backlog".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(2, "2026-12-20T18:00:00Z", Some("2026-12-19"), None, false, None, None),
                    entry(5, "2026-12-18T12:00:00Z", None, None, false, None, None),
                    entry(7, "2026-12-14T10:00:00Z", None, None, false, None, None),
                    entry(9, "2026-12-10T09:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-library".into(),
                name: "In Library".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(0, "2026-12-21T10:00:00Z", Some("2026-11-01"), Some("2026-11-18"), true, None, None),
                    entry(1, "2026-12-20T15:00:00Z", Some("2026-10-05"), Some("2026-10-12"), true, None, None),
                    entry(2, "2026-12-19T20:00:00Z", Some("2026-12-19"), None, false, None, None),
                    entry(3, "2026-12-15T11:00:00Z", Some("2026-09-02"), Some("2026-09-14"), true, None, None),
                    entry(4, "2026-12-12T10:00:00Z", Some("2026-08-10"), Some("2026-08-15"), true, None, None),
                    entry(6, "2026-12-09T10:00:00Z", None, None, false, None, None),
                    entry(8, "2026-12-08T10:00:00Z", None, None, false, None, None),
                    entry(10, "2026-12-05T10:00:00Z", Some("2026-07-01"), Some("2026-07-22"), true, None, None),
                ],
            },
            LibraryList {
                id: "list-played".into(),
                name: "Played".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(
                        0,
                        "2026-11-18T22:00:00Z",
                        Some("2026-11-01"),
                        Some("2026-11-18"),
                        true,
                        Some(10),
                        Some("Still the gold standard for JRPG pacing. Looks razor-sharp on the RG35XXSP 4:3 IPS screen."),
                    ),
                    entry(
                        1,
                        "2026-10-12T22:00:00Z",
                        Some("2026-10-05"),
                        Some("2026-10-12"),
                        true,
                        Some(10),
                        Some("Unmatched atmosphere and level design. Pure perfection in handheld mode."),
                    ),
                    entry(
                        3,
                        "2026-09-14T22:00:00Z",
                        Some("2026-09-02"),
                        Some("2026-09-14"),
                        true,
                        Some(9),
                        Some("Tactical Soul system makes every room exciting. Best GBA Castlevania."),
                    ),
                    entry(
                        4,
                        "2026-08-15T22:00:00Z",
                        Some("2026-08-10"),
                        Some("2026-08-15"),
                        true,
                        Some(9),
                        Some("Tense pacing and unforgettable SA-X encounters."),
                    ),
                    entry(
                        10,
                        "2026-07-22T22:00:00Z",
                        Some("2026-07-01"),
                        Some("2026-07-22"),
                        true,
                        Some(9),
                        Some("Incredible D-pad feel through PortMaster!"),
                    ),
                    entry(
                        2,
                        "2026-12-19T22:00:00Z",
                        Some("2026-12-19"),
                        None,
                        false,
                        None,
                        None,
                    ),
                ],
            },
            LibraryList {
                id: "list-finished".into(),
                name: "Finished".into(),
                pinned: false,
                built_in: true,
                entries: vec![
                    entry(0, "2026-11-18T22:00:00Z", Some("2026-11-01"), Some("2026-11-18"), true, None, None),
                    entry(1, "2026-10-12T22:00:00Z", Some("2026-10-05"), Some("2026-10-12"), true, None, None),
                    entry(3, "2026-09-14T22:00:00Z", Some("2026-09-02"), Some("2026-09-14"), true, None, None),
                    entry(4, "2026-08-15T22:00:00Z", Some("2026-08-10"), Some("2026-08-15"), true, None, None),
                    entry(10, "2026-07-22T22:00:00Z", Some("2026-07-01"), Some("2026-07-22"), true, None, None),
                ],
            },
            LibraryList {
                id: "list-gba-gems".into(),
                name: "RG35XXSP Gems".into(),
                pinned: true,
                built_in: false,
                entries: vec![
                    entry(2, "2026-12-19T20:00:00Z", Some("2026-12-19"), None, false, None, None),
                    entry(3, "2026-12-15T11:00:00Z", Some("2026-09-02"), Some("2026-09-14"), true, None, None),
                    entry(4, "2026-12-12T10:00:00Z", Some("2026-08-10"), Some("2026-08-15"), true, None, None),
                    entry(6, "2026-12-09T10:00:00Z", None, None, false, None, None),
                    entry(8, "2026-12-08T10:00:00Z", None, None, false, None, None),
                ],
            },
            LibraryList {
                id: "list-cozy-flights".into(),
                name: "Flight Picks".into(),
                pinned: true,
                built_in: false,
                entries: vec![
                    entry(0, "2026-12-04T10:00:00Z", Some("2026-11-01"), Some("2026-11-18"), true, None, None),
                    entry(5, "2026-12-03T10:00:00Z", None, None, false, None, None),
                    entry(10, "2026-12-02T10:00:00Z", Some("2026-07-01"), Some("2026-07-22"), true, None, None),
                ],
            },
        ],
    }
}

pub fn demo_search(filter: &SearchFilter) -> SearchResult {
    let mut games = demo_catalog();
    if let Some(ref q) = filter.search {
        let ql = q.trim().to_lowercase();
        if !ql.is_empty() {
            games.retain(|g| {
                g.name.to_lowercase().contains(&ql)
                    || g.developer.to_lowercase().contains(&ql)
                    || g.platforms.iter().any(|p| p.to_lowercase().contains(&ql))
                    || g.genres.iter().any(|p| p.to_lowercase().contains(&ql))
            });
        }
    }
    if let Some(ref plats) = filter.platforms {
        games.retain(|g| {
            plats.iter().any(|p| {
                g.platforms
                    .iter()
                    .any(|gp| gp.to_lowercase().contains(&p.to_lowercase()))
            })
        });
    }
    if let Some(before) = filter.release_before {
        games.retain(|g| g.release_date.map(|d| d <= before).unwrap_or(false));
    }
    if let Some(after) = filter.release_after {
        games.retain(|g| g.release_date.map(|d| d >= after).unwrap_or(false));
    }
    match filter.sort.as_deref() {
        Some("user_rating") | Some("critic_rating") => {
            games.sort_by_key(|g| std::cmp::Reverse(g.best_score()));
        }
        Some("release_date") => {
            games.sort_by_key(|g| std::cmp::Reverse(g.release_date));
        }
        Some("name") => {
            games.sort_by(|a, b| a.name.cmp(&b.name));
        }
        _ => {}
    }
    let total = games.len();
    SearchResult { total, games }
}

pub fn demo_media_for(_game: &Game) -> Vec<GameMediaItem> {
    vec![
        GameMediaItem {
            kind: "screenshot".into(),
            id: "demo-shot://1".into(),
            label: "Screenshot 1".into(),
        },
        GameMediaItem {
            kind: "screenshot".into(),
            id: "demo-shot://2".into(),
            label: "Screenshot 2".into(),
        },
        GameMediaItem {
            kind: "artwork".into(),
            id: "demo-shot://3".into(),
            label: "Artwork 1".into(),
        },
    ]
}
