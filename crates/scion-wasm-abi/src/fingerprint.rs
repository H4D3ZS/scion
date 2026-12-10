//! Deterministic SHA-256 `native_abi_fingerprint()` pinning the exact native host/guest
//! ABI contract so OTA patches never load against an incompatible native shell binary.

#![forbid(unsafe_code)]

use sha2::{Digest, Sha256};

use crate::{
    ABI_VERSION, EXPORT_ABI_VERSION, EXPORT_ADVANCE_CLOCK, EXPORT_ALLOC, EXPORT_DISPATCH_EVENT,
    EXPORT_FREE, EXPORT_INIT, EXPORT_NET_DELIVER, EXPORT_ON_LIFECYCLE, EXPORT_ON_VIEWPORT, HOST_MODULE,
    IMPORT_EMIT_EFFECT, IMPORT_LOG, IMPORT_MEASURE_TEXT, IMPORT_NET,
};

/// Computes the deterministic lowercase 64-character SHA-256 hex digest of Project Scion's
/// native Wasm ABI contract.
///
/// Any change to `ABI_VERSION`, exported guest function signatures, sandboxed host imports,
/// `WidgetKind` variants, or `MutationOp` opcodes produces a distinct fingerprint—causing
/// `scion ota build` and `OtaManager` to require a native store release before shipping
/// incompatible OTA patches.
pub fn native_abi_fingerprint() -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("scion-wasm-abi:v{ABI_VERSION}\n").as_bytes());
    hasher.update(format!("host_module:{HOST_MODULE}\n").as_bytes());

    // Guest export contract
    for sig in [
        format!("export:{EXPORT_ABI_VERSION}:()->u32"),
        format!("export:{EXPORT_ALLOC}:(u32)->u32"),
        format!("export:{EXPORT_FREE}:(u32,u32)->()"),
        format!("export:{EXPORT_INIT}:(u32,u32)->u64"),
        format!("export:{EXPORT_DISPATCH_EVENT}:(u32,u32)->u64"),
        format!("export:{EXPORT_ADVANCE_CLOCK}:(u64)->u64"),
        format!("export:{EXPORT_ON_VIEWPORT}:(u32,u32)->u64"),
        format!("export:{EXPORT_ON_LIFECYCLE}:(u32)->u64"),
        format!("export:{EXPORT_NET_DELIVER}:(u32,u32)->u64"),
    ] {
        hasher.update(sig.as_bytes());
        hasher.update(b"\n");
    }

    // Sandboxed host import contract (strictly zero raw objc2 / JNIEnv / native view escape hatch)
    for sig in [
        format!("import:{IMPORT_MEASURE_TEXT}:(u32,u32,f32,u32,f32)->u64"),
        format!("import:{IMPORT_EMIT_EFFECT}:(u32,u32)->i32"),
        format!("import:{IMPORT_LOG}:(u32,u32,u32)->()"),
        format!("import:{IMPORT_NET}:(u32,u32)->i32"),
    ] {
        hasher.update(sig.as_bytes());
        hasher.update(b"\n");
    }

    // Wire schema discriminants
    hasher.update(b"net:bridge=1\n");
    hasher.update(
        b"widgets:Screen=0,View=1,Text=2,Button=3,TextInput=4,ScrollView=5,LazyList=6,MetalSurface=7,Image=8,ProgressBar=9,Shimmer=10,WebView=11,RichTextInput=12,PlatformView=13\n",
    );
    hasher.update(
        b"ops:CreateView=1,DestroyView=2,AttachChild=3,DetachChild=4,SetFrame=5,SetContentSize=6,SetText=7,SetTextStyle=8,SetBackground=9,SetVisibility=10,BindEvent=11,SetImage=12,SetAccessibility=13,BindListTemplate=14,UpdateListItem=15,PushRoute=16,PopRoute=17,PresentSheet=18,DismissSheet=19,RegisterFont=20,SetImagePlaceholder=21,SetFocus=22,SetReturnKeyType=23,SetRefreshing=24,PresentOverlay=25,DismissOverlay=26,SetTransform=27,SetProgress=28,PerformHaptic=29,SetScrollAxis=30,LoadWebView=31,BindPlatformView=32,UpdatePlatformView=33\n",
    );
    hasher.update(
        b"events:Tap=0,TextChanged=1,FocusChanged=2,Scroll=3,Submit=4,LongPress=5,Swipe=6,Refresh=7,Pan=8,Navigation=9\n\
          content_modes:Cover=0,Contain=1,Fill=2\n\
          a11y_roles:None=0,Button=1,Header=2,Text=3,Image=4,Input=5,Link=6,Tab=7,List=8,Alert=9\n",
    );

    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}
