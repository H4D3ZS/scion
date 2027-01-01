//! The iOS end of [`scion_platform::plugin_bridge`]. An adapter is an Objective-C class called
//! `ScionPlugin<Name>`, which its Swift file declares with `@objc`; it is found by that name, so an app and
//! a plugin need no `unsafe` and register nothing.
//!
//! The linker drops a class that nothing names from a static library. An adapter that is linked that way
//! needs `-ObjC`, which the generated Xcode project passes.

use std::ffi::CString;
use std::ptr::NonNull;
use std::sync::Arc;

use block2::RcBlock;
use dispatch2::{DispatchQoS, DispatchQueue, GlobalQueueIdentifier};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Sel};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_core_foundation::CGRect;
use objc2_foundation::NSString;
use objc2_ui_kit::UIView;
use scion_platform::plugin_bridge::{self, Invocation, PluginHost, native_name, view_slot};

use super::{PlatformViewHandlers, register_platform_view_with};

/// Connects the bridge. `launch::ready` calls it on the main thread, before a handler or a screen of the app.
pub(crate) fn install() {
    plugin_bridge::install(Arc::new(IosPlugins));
}

struct IosPlugins;

/// The adapter class of `plugin`, if it is in this app.
fn adapter(plugin: &str) -> Option<&'static AnyClass> {
    AnyClass::get(&CString::new(format!("ScionPlugin{}", native_name(plugin))).ok()?)
}

/// The adapter, if it has the class method `selector`. Sending one it does not have ends the app.
fn adapter_with(plugin: &str, selector: Sel) -> Result<&'static AnyClass, String> {
    let class = adapter(plugin).ok_or_else(|| format!("ScionPlugin{} is not in this app", native_name(plugin)))?;
    match class.class_method(selector) {
        Some(_) => Ok(class),
        None => Err(format!("{class} has no +{selector}")),
    }
}

impl PluginHost for IosPlugins {
    fn platform(&self) -> &str {
        "ios"
    }

    fn describe(&self, plugin: &str) -> Result<Option<String>, String> {
        if adapter(plugin).is_none() {
            return Ok(None);
        }
        let class = adapter_with(plugin, sel!(scionDescribe))?;
        // SAFETY: `+scionDescribe` takes nothing and returns an `NSString`; the class has it.
        let text: Option<Retained<NSString>> = unsafe { msg_send![class, scionDescribe] };
        text.map(|text| Some(text.to_string())).ok_or_else(|| "it describes itself with nil".to_owned())
    }

    fn invoke(&self, call: &Invocation<'_>) -> Result<(), String> {
        let class = adapter_with(call.plugin, sel!(scionInvoke:method:args:reply:))?;
        let (id, method, args) = (call.id, call.method.to_owned(), call.args.to_owned());
        let send = move || {
            // The adapter copies the block and calls it from any thread; it holds nothing.
            let reply = RcBlock::new(|id: u64, message: NonNull<NSString>| {
                // SAFETY: the adapter passes a live `NSString` for the time of the call.
                let message = unsafe { message.as_ref() }.to_string();
                scion_core::crash::guard_mut("pluginReply", || (), || {
                    plugin_bridge::deliver(id, &message);
                });
            });
            let (method, args) = (NSString::from_str(&method), NSString::from_str(&args));
            // SAFETY: the class has the method, and this is the signature that the generated adapter
            // declares: `UInt64`, two `String`s and an escaping block of `UInt64` and `String`.
            let () = unsafe { msg_send![class, scionInvoke: id, method: &*method, args: &*args, reply: &*reply] };
        };
        if call.main {
            DispatchQueue::main().exec_async(send);
        } else {
            DispatchQueue::global_queue(GlobalQueueIdentifier::QualityOfService(DispatchQoS::UserInitiated)).exec_async(send);
        }
        Ok(())
    }

    fn cancel(&self, plugin: &str, id: u64) {
        match adapter_with(plugin, sel!(scionCancel:)) {
            // SAFETY: `+scionCancel:` takes a `UInt64` and returns nothing; the class has it.
            Ok(class) => unsafe { msg_send![class, scionCancel: id] },
            Err(why) => self.note(&why),
        }
    }

    fn notify(&self, plugin: &str, hook: &str, payload: &str) {
        let (hook, payload) = (NSString::from_str(hook), NSString::from_str(payload));
        match adapter_with(plugin, sel!(scionNotify:payload:)) {
            // SAFETY: `+scionNotify:payload:` takes two `NSString`s and returns nothing; the class has it.
            Ok(class) => unsafe { msg_send![class, scionNotify: &*hook, payload: &*payload] },
            Err(why) => self.note(&why),
        }
    }

    fn register_view(&self, plugin: &str, view: &str) {
        let (plugin, view) = (plugin.to_owned(), view.to_owned());
        let register = move |mtm| register_platform_view_with(view_slot(&plugin, &view), mtm, view_handlers(&plugin, &view));
        match MainThreadMarker::new() {
            Some(mtm) => register(mtm),
            // The slots are the main thread's.
            None => DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = MainThreadMarker::new() {
                    register(mtm);
                }
            }),
        }
    }

    fn on_main_thread(&self) -> bool {
        MainThreadMarker::new().is_some()
    }

    fn note(&self, line: &str) {
        crate::app::log_unsupported_once(line);
    }
}

fn view_handlers(plugin: &str, view: &str) -> PlatformViewHandlers {
    let class = |selector| adapter_with(plugin, selector).ok();
    let make = class(sel!(scionMakeView:params:));
    let update = class(sel!(scionUpdateView:named:params:));
    let remove = class(sel!(scionRemoveView:named:));
    let name = NSString::from_str(view);
    let (of_update, of_remove) = (name.clone(), name.clone());
    PlatformViewHandlers {
        create: Box::new(move |params, mtm| {
            let params = NSString::from_str(params);
            let made: Option<Retained<UIView>> = make.and_then(|class| {
                // SAFETY: `+scionMakeView:params:` takes two `NSString`s and returns a `UIView` or nil; the
                // class has it, and this is the main thread.
                unsafe { msg_send![class, scionMakeView: &*name, params: &*params] }
            });
            // Discovery found the view, so nil is the adapter's own doing for these parameters.
            made.unwrap_or_else(|| {
                crate::app::log_unsupported_once(&format!("a plugin made no view for `{name}`"));
                UIView::initWithFrame(mtm.alloc(), CGRect::ZERO)
            })
        }),
        update: update.map(|class| -> super::PlatformViewUpdate {
            Box::new(move |mounted, params, _| {
                let params = NSString::from_str(params);
                // SAFETY: a `UIView` and two `NSString`s in, nothing out; the class has it.
                unsafe { msg_send![class, scionUpdateView: mounted, named: &*of_update, params: &*params] }
            })
        }),
        unmount: remove.map(|class| -> super::PlatformViewUnmount {
            Box::new(move |mounted, _| {
                // SAFETY: a `UIView` and an `NSString` in, nothing out; the class has it.
                unsafe { msg_send![class, scionRemoveView: mounted, named: &*of_remove] }
            })
        }),
    }
}
