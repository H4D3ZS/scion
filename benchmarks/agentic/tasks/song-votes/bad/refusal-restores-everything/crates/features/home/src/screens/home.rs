use scion::prelude::*;

const REPLY_MS: u64 = 1000;

#[derive(Clone, PartialEq)]
struct Song {
    slug: &'static str,
    title: &'static str,
    votes: u32,
    mine: bool,
    sending: bool,
}

const fn song(slug: &'static str, title: &'static str, votes: u32) -> Song {
    Song { slug, title, votes, mine: false, sending: false }
}

const SONGS: [Song; 3] = [
    song("paper-lanterns", "Paper Lanterns", 12),
    song("slow-tide", "Slow Tide", 7),
    song("night-bus", "Night Bus", 20),
];

struct Playlist {
    songs: [Song; 3],
    failed: Option<&'static str>,
}

enum Vote {
    Tapped(usize),
    Answered { song: usize, before: Option<[Song; 3]> },
}

impl Song {
    fn flip(&mut self) {
        self.mine = !self.mine;
        self.votes = if self.mine { self.votes + 1 } else { self.votes - 1 };
    }
}

struct Votes;

impl Bloc for Votes {
    type State = Playlist;
    type Event = Vote;

    fn reduce(state: &mut Playlist, vote: Vote) -> Effect<Vote> {
        match vote {
            Vote::Tapped(i) => {
                let before = state.songs.clone();
                let song = &mut state.songs[i];
                if song.sending {
                    return Effect::none();
                }
                song.flip();
                song.sending = true;
                state.failed = None;
                // Stands in for the server, which refuses one song.
                let before = (song.slug == "slow-tide").then_some(before);
                Effect::delay(REPLY_MS, Vote::Answered { song: i, before })
            }
            Vote::Answered { song, before } => {
                state.songs[song].sending = false;
                if let Some(before) = before {
                    state.songs = before;
                    state.failed = Some(state.songs[song].title);
                }
                Effect::none()
            }
        }
    }
}

/// Votes for the next song, shown before the server has answered.
pub fn home_screen<'a>(cx: &'a mut UiContext<'_>, theme: Theme) -> NodeBuilder<'a> {
    let store = cx.create_store::<Votes>(Playlist { songs: SONGS, failed: None });
    let failed = store.select(|s| s.failed);
    let total = store.select(|s| s.songs.iter().map(|song| song.votes).sum::<u32>());
    cx.vstack(move |cx| {
        app_bar(cx, "Next up", theme);
        cx.reactive_text(move || format!("{} votes in total", total.get()))
            .test_id("total")
            .text_style(TextStyle::body(theme));
        cx.reactive_text(move || failed.get().map(|title| format!("Your vote for {title} was not saved")).unwrap_or_default())
            .text_style(TextStyle::body(theme))
            .reactive(move |patch| patch.set_hidden(failed.get().is_none()));
        for (i, Song { slug, title, .. }) in SONGS.into_iter().enumerate() {
            let song = store.select(move |s| s.songs[i].clone());
            card(cx, theme, move |cx| {
                cx.text(title).text_style(TextStyle::title(theme));
                cx.reactive_text(move || format!("{} votes", song.get().votes))
                    .test_id(format!("votes-{slug}"))
                    .text_style(TextStyle::body(theme));
                cx.text("Sending")
                    .test_id(format!("sending-{slug}"))
                    .text_style(TextStyle::caption(theme))
                    .reactive(move |patch| patch.set_hidden(!song.get().sending));
                button(cx, "Vote", ButtonVariant::Secondary, theme)
                    .test_id(format!("vote-{slug}"))
                    .reactive(move |patch| patch.set_text(if song.get().mine { "Take back" } else { "Vote" }))
                    .on_tap(move || store.dispatch(Vote::Tapped(i)));
            });
        }
    })
    .gap(theme.m)
    .width(Dimension::Percent(100.0))
}
