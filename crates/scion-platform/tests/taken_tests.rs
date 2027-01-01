//! Photos, videos and documents that an app was given belong to the person who was signed in. No device here: the camera and
//! the pickers are stand-ins that answer when the test says so.
#![cfg(all(feature = "sdk-camera", feature = "sdk-photos", feature = "sdk-document-picker", feature = "sdk-audio"))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};

use scion_core::{Failure, signed_out};
use scion_platform::sdk::camera::{self, CameraController, CameraFacing, CaptureCallback, CapturedMedia};
use scion_platform::sdk::document_picker::{self, DocumentPickerOptions, DocumentPickerProvider, PickCallback, PickedDocument};
use scion_platform::sdk::photos::{self, PhotoPicker, PhotoPickerOptions, PhotosPickCallback, PickedMedia};
use scion_platform::sdk::{SdkError, audio, taken};

/// There is one camera in a process, and one sign-out is everybody's.
fn alone(name: &str) -> (MutexGuard<'static, ()>, PathBuf) {
    static TURN: Mutex<()> = Mutex::new(());
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let cache = std::env::temp_dir().join(format!("scion-taken-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    std::fs::create_dir_all(&cache).unwrap();
    taken::install(cache.clone());
    (turn, cache)
}

/// What a sign-out says about these files. Other parts are missing here and say so; that is not what this is about.
fn sign_out() -> Option<Failure> {
    what_is_left_of("photos, videos")
}

fn what_is_left_of(part: &str) -> Option<Failure> {
    signed_out().left.into_iter().find(|left| left.what.starts_with(part)).map(|left| left.why)
}

fn file(name: &str) -> PathBuf {
    let path = taken::place(name).unwrap();
    std::fs::write(&path, b"passport").unwrap();
    path
}

fn media(path: PathBuf) -> CapturedMedia {
    CapturedMedia { path, width: 0, height: 0 }
}

/// A camera whose answers wait.
#[derive(Clone, Default)]
struct Slow {
    photo: Arc<Mutex<Option<CaptureCallback>>>,
    clip: Arc<Mutex<Option<CaptureCallback>>>,
}

impl CameraController for Slow {
    fn capture_photo(&self, callback: CaptureCallback) {
        *self.photo.lock().unwrap() = Some(callback);
    }
    fn start_recording(&self) -> Result<(), SdkError> {
        Ok(())
    }
    fn stop_recording(&self, callback: CaptureCallback) {
        *self.clip.lock().unwrap() = Some(callback);
    }
    fn toggle_torch(&self, _: bool) {}
    fn switch_camera(&self, _: CameraFacing) {}
    fn set_zoom(&self, _: f32) {}
}

#[test]
fn two_files_of_one_name_are_two_files() {
    let (_turn, cache) = alone("names");
    let (one, other) = (file("invoice.pdf"), file("invoice.pdf"));
    assert_ne!(one, other);
    assert!([&one, &other].iter().all(|path| path.file_name().unwrap() == "invoice.pdf" && path.starts_with(cache.join(taken::FOLDER))));
    // A name that another app has thought of leads nowhere else.
    for name in ["../../outside", "/etc/passwd", "..", ""] {
        let path = taken::place(name).unwrap();
        assert_eq!(path.parent().unwrap().parent().unwrap(), cache.join(taken::FOLDER), "{name:?} became {path:?}");
    }
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn a_sign_out_deletes_what_was_taken_and_nothing_of_the_app() {
    let (_turn, cache) = alone("gone");
    assert_eq!(sign_out(), None, "nothing was ever taken");
    let photo = file("photo.jpg");
    // What earlier versions left directly in the cache, and what is the app's.
    for name in ["scion-photo-1.jpg", "scion-video-2.mov", "scion-media-3.png", "report.pdf"] {
        std::fs::write(cache.join(name), b"x").unwrap();
    }
    std::fs::create_dir_all(cache.join("scion-documents/7")).unwrap();
    std::fs::write(cache.join("scion-documents/7/contract.pdf"), b"x").unwrap();
    assert_eq!(sign_out(), None);
    assert!(!photo.exists());
    let left: Vec<_> = std::fs::read_dir(&cache).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    assert_eq!(left, ["report.pdf"]);
    // The next person takes one.
    assert!(file("photo.jpg").exists());
    let _ = std::fs::remove_dir_all(&cache);
}

#[cfg(unix)]
#[test]
fn what_cannot_be_deleted_is_said() {
    use std::os::unix::fs::PermissionsExt;
    let (_turn, cache) = alone("stays");
    let photo = file("photo.jpg");
    let own = photo.parent().unwrap().to_owned();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o555)).unwrap();
    let why = sign_out();
    std::fs::set_permissions(&own, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(matches!(&why, Some(Failure::Failed(why)) if why.contains(taken::FOLDER)), "{why:?}");
    assert!(photo.exists());
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn a_photo_that_comes_after_the_sign_out_is_deleted_and_not_handed_over() {
    let (_turn, cache) = alone("late");
    let slow = Slow::default();
    camera::install(slow.clone());
    let (told, hears) = mpsc::channel();
    let ask = |told: &mpsc::Sender<_>| {
        let told = told.clone();
        camera::capture_photo(Box::new(move |answer| told.send(answer).unwrap()));
    };
    // In time.
    ask(&told);
    let photo = file("photo.jpg");
    slow.photo.lock().unwrap().take().unwrap()(Ok(media(photo.clone())));
    assert_eq!(hears.recv().unwrap(), Ok(media(photo)));

    ask(&told);
    assert_eq!(sign_out(), None);
    let photo = file("photo.jpg");
    slow.photo.lock().unwrap().take().unwrap()(Ok(media(photo.clone())));
    let answer = hears.recv().unwrap();
    assert!(matches!(&answer, Err(SdkError::Failed(why)) if why.contains("signed out")), "{answer:?}");
    assert!(!photo.exists(), "the last person's photo is still there");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn a_recording_ends_with_the_sign_out_and_its_file_goes() {
    let (_turn, cache) = alone("clip");
    let slow = Slow::default();
    camera::install(slow.clone());
    camera::start_recording().unwrap();
    assert_eq!(sign_out(), None);
    let stopped = slow.clip.lock().unwrap().take().expect("the camera films the next person");
    let clip = file("clip.mov");
    stopped(Ok(media(clip.clone())));
    assert!(!clip.exists());

    // Nothing runs any more, so the next sign-out stops nothing.
    assert_eq!(sign_out(), None);
    assert!(slow.clip.lock().unwrap().is_none());

    // The next person records, and gets theirs.
    camera::start_recording().unwrap();
    let (told, hears) = mpsc::channel();
    camera::stop_recording(Box::new(move |answer| told.send(answer).unwrap()));
    let clip = file("clip.mov");
    slow.clip.lock().unwrap().take().unwrap()(Ok(media(clip.clone())));
    assert_eq!(hears.recv().unwrap(), Ok(media(clip)));
    let _ = std::fs::remove_dir_all(&cache);
}

struct Pickers(Arc<Mutex<Option<PhotosPickCallback>>>, Arc<Mutex<Option<PickCallback>>>);

impl PhotoPicker for Pickers {
    fn pick(&self, _: &PhotoPickerOptions, callback: PhotosPickCallback) {
        *self.0.lock().unwrap() = Some(callback);
    }
}

impl DocumentPickerProvider for Pickers {
    fn pick(&self, _: &DocumentPickerOptions, callback: PickCallback) {
        *self.1.lock().unwrap() = Some(callback);
    }
}

#[test]
fn what_was_picked_after_the_sign_out_goes_too_and_a_file_of_somebody_else_stays() {
    let (_turn, cache) = alone("picked");
    let (pictures, documents) = (Arc::default(), Arc::default());
    photos::install(Pickers(Arc::clone(&pictures), Arc::default()));
    document_picker::install(Pickers(Arc::default(), Arc::clone(&documents)));
    let refused = Arc::new(Mutex::new(0));
    let (one, other) = (Arc::clone(&refused), Arc::clone(&refused));
    photos::pick(PhotoPickerOptions::default(), Box::new(move |answer| *one.lock().unwrap() += u32::from(answer.is_err())));
    document_picker::pick(DocumentPickerOptions::default(), Box::new(move |answer| *other.lock().unwrap() += u32::from(answer.is_err())));
    assert_eq!(sign_out(), None);

    let (picture, copy) = (file("face.png"), file("contract.pdf"));
    // Without a copy the path leads to the system's file, or to another app's.
    let theirs = std::env::temp_dir().join(format!("scion-not-ours-{}.pdf", std::process::id()));
    std::fs::write(&theirs, b"x").unwrap();
    let document = |path: &Path| PickedDocument {
        name: "contract.pdf".into(),
        uri: String::new(),
        local_path: Some(path.to_owned()),
        mime_type: String::new(),
        size_bytes: 0,
    };
    pictures.lock().unwrap().take().unwrap()(Ok(vec![PickedMedia { path: picture.clone(), mime_type: String::new(), is_video: false }]));
    documents.lock().unwrap().take().unwrap()(Ok(vec![document(&copy), document(&theirs)]));
    assert_eq!(*refused.lock().unwrap(), 2, "the next person was handed what the last one picked");
    assert!(!picture.exists() && !copy.exists());
    assert!(theirs.exists(), "a file that is not ours was deleted");
    let _ = std::fs::remove_file(&theirs);
    let _ = std::fs::remove_dir_all(&cache);
}

struct Microphone(Arc<AtomicBool>, PathBuf);

impl audio::AudioBackend for Microphone {
    fn play(&self, _: audio::SoundId, _: &Path, _: bool, _: f32) -> Result<(), SdkError> {
        Ok(())
    }
    fn pause(&self, _: audio::SoundId) {}
    fn resume(&self, _: audio::SoundId) {}
    fn stop(&self, _: audio::SoundId) {}
    fn stop_all(&self) -> Result<(), SdkError> {
        Ok(())
    }
    fn set_volume(&self, _: audio::SoundId, _: f32) {}
    fn start_recording(&self, _: &Path) -> Result<(), SdkError> {
        self.0.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn stop_recording(&self) -> Result<PathBuf, SdkError> {
        if self.1.as_os_str().is_empty() {
            return Err(SdkError::Failed("it does not stop".to_owned()));
        }
        self.0.store(false, Ordering::SeqCst);
        Ok(self.1.clone())
    }
    fn is_recording(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// The app has said where the sound goes, so the file is not ours to delete.
#[test]
fn the_microphone_ends_with_the_sign_out_and_its_file_stays() {
    let (_turn, cache) = alone("sound");
    let (runs, sound) = (Arc::new(AtomicBool::new(false)), cache.join("memo.m4a"));
    std::fs::write(&sound, b"x").unwrap();
    audio::install(Microphone(Arc::clone(&runs), sound.clone()));
    audio::start_recording(&sound).unwrap();
    assert!(runs.load(Ordering::SeqCst));
    assert_eq!(what_is_left_of("the microphone"), None);
    assert!(!runs.load(Ordering::SeqCst), "the microphone listens to the next person");
    assert!(sound.exists());

    audio::install(Microphone(Arc::new(AtomicBool::new(true)), PathBuf::new()));
    let why = what_is_left_of("the microphone").expect("it still listens, and somebody has to hear it");
    assert!(why.message().contains("it does not stop"), "{why:?}");
    audio::install(Microphone(Arc::new(AtomicBool::new(false)), PathBuf::new()));
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn a_document_leaves_the_inbox_and_goes_with_the_sign_out() {
    let (_turn, cache) = alone("inbox");
    let inbox = cache.join("inbox-of-the-system");
    std::fs::create_dir_all(&inbox).unwrap();
    let sent = inbox.join("passport.pdf");
    std::fs::write(&sent, b"passport").unwrap();

    let ours = taken::take_in(&sent, "passport.pdf").unwrap();
    assert!(!sent.exists(), "no sign-out looks into the inbox");
    assert_eq!(std::fs::read(&ours).unwrap(), b"passport");
    assert_eq!(ours.file_name().unwrap(), "passport.pdf");

    assert_eq!(sign_out(), None);
    assert!(!ours.exists());
    assert!(taken::take_in(&sent, "passport.pdf").is_err(), "a file that is not there is an error, and no path");
}
