//! What plays belongs to the person who was signed in. No device here: the player is a stand-in, and a slow file is slow for as long as
//! the test says.
#![cfg(feature = "sdk-audio")]

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use scion_core::{Failure, signed_out};
use scion_platform::sdk::SdkError;
use scion_platform::sdk::audio::{self, AudioBackend, SoundId};

/// There is one backend in a process, and one sign-out is everybody's.
fn alone() -> MutexGuard<'static, ()> {
    static TURN: Mutex<()> = Mutex::new(());
    TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Default)]
struct Player {
    playing: Arc<Mutex<Vec<SoundId>>>,
    /// Told when a file is being prepared, and waits for the word.
    slow: Option<(Sender<()>, Mutex<Receiver<()>>)>,
    refuses: bool,
}

impl AudioBackend for Player {
    fn play(&self, id: SoundId, _: &Path, _: bool, _: f32) -> Result<(), SdkError> {
        if let Some((begins, go)) = &self.slow {
            begins.send(()).unwrap();
            go.lock().unwrap().recv_timeout(Duration::from_secs(20)).expect("the sign-out waits for the file");
        }
        self.playing.lock().unwrap().push(id);
        Ok(())
    }
    fn pause(&self, _: SoundId) {}
    fn resume(&self, _: SoundId) {}
    fn stop(&self, id: SoundId) {
        self.playing.lock().unwrap().retain(|playing| *playing != id);
    }
    fn stop_all(&self) -> Result<(), SdkError> {
        if self.refuses {
            return Err(SdkError::Failed("it plays on".to_owned()));
        }
        self.playing.lock().unwrap().clear();
        Ok(())
    }
    fn set_volume(&self, _: SoundId, _: f32) {}
    fn start_recording(&self, _: &Path) -> Result<(), SdkError> {
        Ok(())
    }
    fn stop_recording(&self) -> Result<PathBuf, SdkError> {
        Err(SdkError::Failed("no recording in progress".to_owned()))
    }
    fn is_recording(&self) -> bool {
        false
    }
}

/// A file that is there. Nobody reads it.
fn song() -> PathBuf {
    std::env::current_exe().unwrap()
}

/// What a sign-out says about the sounds. Other parts are missing here and say so.
fn sign_out() -> Option<Failure> {
    signed_out().left.into_iter().find(|left| left.what == "the sounds that play").map(|left| left.why)
}

#[test]
fn every_sound_ends_with_the_sign_out_and_the_next_person_can_play_one() {
    let _turn = alone();
    let player = Player::default();
    let playing = Arc::clone(&player.playing);
    audio::install(player);
    audio::play(song(), true, 1.0).unwrap();
    audio::play(song(), false, 1.0).unwrap();
    assert_eq!(playing.lock().unwrap().len(), 2);

    assert_eq!(sign_out(), None);
    assert!(playing.lock().unwrap().is_empty(), "nobody has a handle any more that could stop it");

    let id = audio::play(song(), false, 1.0).unwrap();
    assert_eq!(*playing.lock().unwrap(), [id]);
}

#[test]
fn a_sound_that_plays_on_is_named() {
    let _turn = alone();
    audio::install(Player { refuses: true, ..Player::default() });
    let why = sign_out().expect("somebody has to hear it");
    assert!(why.message().contains("it plays on"), "{why:?}");
    audio::install(Player::default());
}

/// A long file is prepared on a thread, and the sign-out is on the UI thread.
#[test]
fn a_sign_out_does_not_wait_for_a_file_that_is_being_prepared_and_it_does_not_begin() {
    let _turn = alone();
    let ((begins, begun), (go, goes)) = (channel(), channel());
    let player = Player { slow: Some((begins, Mutex::new(goes))), ..Player::default() };
    let playing = Arc::clone(&player.playing);
    audio::install(player);
    let asks = std::thread::spawn(|| audio::play(song(), false, 1.0));
    begun.recv().unwrap();
    assert_eq!(sign_out(), None);
    go.send(()).unwrap();
    let answer = asks.join().unwrap();
    assert!(answer.is_err(), "who asked for it is gone: {answer:?}");
    assert!(playing.lock().unwrap().is_empty());
    audio::install(Player::default());
}
