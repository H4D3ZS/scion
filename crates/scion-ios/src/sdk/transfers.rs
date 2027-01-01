//! `scion_platform::sdk::transfers` over a background `NSURLSession`. The system moves the files in a process of its own
//! and starts the app when all of them are over, without a scene. It knows the session by its name, so the session is
//! made again with the same one in every run, before the launch is over.

use std::sync::{Mutex, OnceLock, PoisonError};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{AllocAnyThread, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSError, NSHTTPURLResponse, NSMutableURLRequest, NSString, NSURL, NSURLSession,
    NSURLSessionConfiguration, NSURLSessionDelegate, NSURLSessionDownloadDelegate, NSURLSessionDownloadTask,
    NSURLSessionTask, NSURLSessionTaskDelegate,
};
use objc2_ui_kit::{UIApplication, UIApplicationDelegate};
use scion_core::Failure;
use scion_platform::sdk::transfers::{self, Handover, Label, State, Transfer, TransferProvider, What};

use crate::app::ScionAppDelegate;

/// `NSURLErrorCancelled`.
const CANCELLED: isize = -999;

struct IosTransfers;

/// Makes the session, which gives the app what came while it was away.
pub(crate) fn install() {
    // The book first, and then the session, which says at once what came.
    transfers::install(crate::sdk::no_backup_folder("transfers"), IosTransfers);
}

impl TransferProvider for IosTransfers {
    fn start(&self, transfer: &Transfer, label: &Label) -> Result<(), Failure> {
        let url = NSURL::URLWithString(&NSString::from_str(&transfer.url))
            .ok_or_else(|| Failure::Failed(format!("transfer `{}`: iOS reads no address there", transfer.id)))?;
        let request = NSMutableURLRequest::requestWithURL(&url);
        for (name, value) in &transfer.headers {
            request.setValue_forHTTPHeaderField(Some(&NSString::from_str(value)), &NSString::from_str(name));
        }
        request.setAllowsExpensiveNetworkAccess(!transfer.wifi_only);
        let task: Retained<NSURLSessionTask> = match &transfer.what {
            What::Download { .. } => Retained::into_super(session().downloadTaskWithRequest(&request)),
            What::Upload { from, method } => {
                request.setHTTPMethod(&NSString::from_str(method));
                let file = NSURL::fileURLWithPath(&NSString::from_str(&from.to_string_lossy()));
                Retained::into_super(Retained::into_super(session().uploadTaskWithRequest_fromFile(&request, &file)))
            }
        };
        // The system keeps it with the task.
        task.setTaskDescription(Some(&NSString::from_str(&label.write())));
        task.resume();
        Ok(())
    }

    fn cancel(&self, id: &str) {
        let id = id.to_owned();
        stop(move |label| label.id == id);
    }

    fn stop_strays(&self) -> Result<(), Failure> {
        stop(|label| !transfers::is_current(label));
        Err(Failure::Inconclusive("iOS was asked to stop them, and does not say when it has. The app hears of none".to_owned()))
    }
}

/// Cancels every task of this module that `which` names.
fn stop(which: impl Fn(&Label) -> bool + 'static) {
    let stop = RcBlock::new(move |tasks: std::ptr::NonNull<NSArray<NSURLSessionTask>>| {
        // SAFETY: the array that the session passes to the handler, alive for this call.
        for task in unsafe { tasks.as_ref() }.iter() {
            if label(&task).is_some_and(|label| which(&label)) {
                task.cancel();
            }
        }
    });
    // SAFETY: the session outlives the call, and the block touches nothing of another thread.
    unsafe { session().getAllTasksWithCompletionHandler(&stop) };
}

fn label(task: &NSURLSessionTask) -> Option<Label> {
    Label::read(&task.taskDescription()?.to_string())
}

/// What iOS calls the session of this module.
fn session_name() -> String {
    let app = NSBundle::mainBundle().bundleIdentifier().map(|id| id.to_string()).unwrap_or_default();
    format!("{app}.scion.transfers")
}

fn session() -> &'static NSURLSession {
    static SESSION: OnceLock<Retained<NSURLSession>> = OnceLock::new();
    SESSION.get_or_init(|| {
        let name = NSString::from_str(&session_name());
        let config = NSURLSessionConfiguration::backgroundSessionConfigurationWithIdentifier(&name);
        let delegate: Retained<ScionTransferDelegate> = {
            let this = ScionTransferDelegate::alloc().set_ivars(());
            // SAFETY: plain `-[NSObject init]` on a freshly allocated instance.
            unsafe { msg_send![super(this), init] }
        };
        // SAFETY: the session retains its delegate; a nil queue gives it a serial queue of its own.
        unsafe {
            NSURLSession::sessionWithConfiguration_delegate_delegateQueue(&config, Some(ProtocolObject::from_ref(&*delegate)), None)
        }
    })
}

/// What iOS waits for when it has started the app for the session's events.
struct Finished(RcBlock<dyn Fn()>);
// SAFETY: a copied block may be moved to another thread; it is called on the main one.
unsafe impl Send for Finished {}

static FINISHED: Mutex<Handover<Finished>> = Mutex::new(Handover::new());

fn finished() -> std::sync::MutexGuard<'static, Handover<Finished>> {
    FINISHED.lock().unwrap_or_else(PoisonError::into_inner)
}

fn status(task: &NSURLSessionTask) -> u16 {
    let http = task.response().and_then(|response| response.downcast::<NSHTTPURLResponse>().ok());
    http.map_or(0, |http| u16::try_from(http.statusCode()).unwrap_or(0))
}

fn tell(task: &NSURLSessionTask, state: State) {
    finished().told_one();
    if let Some(label) = label(task) {
        scion_core::crash::guard_mut("transfers::on_event", || (), || transfers::dispatch(&label, state));
    }
}

fn count(bytes: i64) -> Option<u64> {
    // -1 is that the server did not say.
    u64::try_from(bytes).ok().filter(|bytes| *bytes > 0)
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements and this class adds no `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "ScionTransferDelegate"]
    struct ScionTransferDelegate;

    unsafe impl NSObjectProtocol for ScionTransferDelegate {}

    unsafe impl NSURLSessionDelegate for ScionTransferDelegate {
        /// Everything that came while the app was away has been told.
        #[unsafe(method(URLSessionDidFinishEventsForBackgroundURLSession:))]
        fn did_finish_events(&self, _session: &NSURLSession) {
            dispatch2::DispatchQueue::main().exec_async(|| {
                let calls = finished().told_all();
                for finished in calls {
                    finished.0.call(());
                }
            });
        }
    }

    unsafe impl NSURLSessionTaskDelegate for ScionTransferDelegate {
        #[unsafe(method(URLSession:task:didSendBodyData:totalBytesSent:totalBytesExpectedToSend:))]
        fn did_send(&self, _session: &NSURLSession, task: &NSURLSessionTask, _now: i64, sent: i64, all: i64) {
            tell(task, State::Moving { done: count(sent).unwrap_or(0), total: count(all) });
        }

        #[unsafe(method(URLSession:task:didCompleteWithError:))]
        fn did_complete(&self, _session: &NSURLSession, task: &NSURLSessionTask, error: Option<&NSError>) {
            let is_upload = label(task).is_some_and(|label| label.to.is_none());
            match error {
                // A download has told already, with its file.
                None if !is_upload => {}
                None => tell(task, State::Done { status: status(task), file: None }),
                Some(error) => {
                    let why = error.localizedDescription().to_string();
                    tell(task, State::Ended(if error.code() == CANCELLED {
                        Failure::NotExecuted("it was cancelled".to_owned())
                    } else if is_upload && task.countOfBytesSent() > 0 {
                        Failure::Inconclusive(why)
                    } else {
                        Failure::Failed(why)
                    }));
                }
            }
        }
    }

    unsafe impl NSURLSessionDownloadDelegate for ScionTransferDelegate {
        /// The file is gone when this returns.
        #[unsafe(method(URLSession:downloadTask:didFinishDownloadingToURL:))]
        fn did_download(&self, _session: &NSURLSession, task: &NSURLSessionDownloadTask, file: &NSURL) {
            let status = status(task);
            // The file of one that was replaced must not take the place of the other's.
            let Some(label) = label(task).filter(transfers::is_current) else { return };
            if !(200..300).contains(&status) {
                return tell(task, State::Done { status, file: None });
            }
            let fetched = file.path().map(|path| std::path::PathBuf::from(path.to_string())).unwrap_or_default();
            tell(task, match label.place(&fetched, &scion_platform::storage::app_data_path("")) {
                Ok(file) => State::Done { status, file: Some(file) },
                Err(why) => State::Ended(why),
            });
        }

        #[unsafe(method(URLSession:downloadTask:didWriteData:totalBytesWritten:totalBytesExpectedToWrite:))]
        fn did_write(&self, _session: &NSURLSession, task: &NSURLSessionDownloadTask, _now: i64, written: i64, all: i64) {
            tell(task, State::Moving { done: count(written).unwrap_or(0), total: count(all) });
        }
    }
);

define_class!(
    /// The app delegate of an app with transfers: [`ScionAppDelegate`], and where iOS says that it started the app for
    /// them. Push builds on this one, when the app has both.
    #[unsafe(super(ScionAppDelegate))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionTransferAppDelegate"]
    pub struct ScionTransferAppDelegate;

    unsafe impl NSObjectProtocol for ScionTransferAppDelegate {}

    unsafe impl UIApplicationDelegate for ScionTransferAppDelegate {
        #[unsafe(method(application:handleEventsForBackgroundURLSession:completionHandler:))]
        fn handle_events(&self, _application: &UIApplication, name: &NSString, completion: &DynBlock<dyn Fn()>) {
            if name.to_string() != session_name() {
                // Another library's, which has no place to put it in an app of ours. Its events go to it when it makes its
                // session again; kept here, iOS would wait for it with ours.
                crate::app::log_unsupported_once(&format!("the background session {name} is not one of `transfers`"));
                return completion.call(());
            }
            session();
            let now = finished().asks(Finished(completion.copy()));
            if let Some(now) = now {
                now.0.call(());
            }
        }
    }
);
