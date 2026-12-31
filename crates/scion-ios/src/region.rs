//! Tells [`scion_core::region`] how the owner of this phone writes numbers, dates and times, and which day it is here: when the
//! application starts, and whenever the system says that one of them has changed.

use objc2::rc::Retained;
use objc2::runtime::NSObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{
    NSCalendar, NSCalendarDayChangedNotification, NSCurrentLocaleDidChangeNotification, NSDateFormatter, NSLocale,
    NSNotification, NSNotificationCenter, NSNumberFormatter, NSNumberFormatterStyle, NSObjectProtocol,
    NSSystemClockDidChangeNotification, NSSystemTimeZoneDidChangeNotification, NSTimeZone, ns_string,
};
use objc2_ui_kit::{UIApplicationSignificantTimeChangeNotification, UIApplicationWillEnterForegroundNotification};
use scion_core::region::{DateOrder, Region, set_region};

define_class!(
    /// Hears that the region, the time zone, the clock or the day has changed.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ScionRegionObserver"]
    struct ScionRegionObserver;

    unsafe impl NSObjectProtocol for ScionRegionObserver {}

    impl ScionRegionObserver {
        #[unsafe(method(regionDidChange:))]
        fn region_did_change(&self, _notification: &NSNotification) {
            // Some of these are posted on a queue of the system's own, and a flush may be running on this one.
            dispatch2::DispatchQueue::main().exec_async(|| {
                let Some(mtm) = MainThreadMarker::new() else { return };
                tell();
                // The type is as large as it was. What this asks for is the flush, which sees that there is another day.
                crate::app::handle_content_size_change(crate::observers::read_current_font_scale(mtm));
            });
        }
    }
);

/// Says what the region is now, and from now on whenever it changes. Once for the process, however many screens it shows.
pub(crate) fn follow(mtm: MainThreadMarker) {
    thread_local! {
        static OBSERVER: std::cell::OnceCell<Retained<ScionRegionObserver>> = const { std::cell::OnceCell::new() };
    }
    tell();
    OBSERVER.with(|observer| {
        observer.get_or_init(|| {
            // SAFETY: `NSObject`'s `init` is valid for a subclass with `()` ivars.
            let observer: Retained<ScionRegionObserver> = unsafe { msg_send![mtm.alloc::<ScionRegionObserver>(), init] };
            let center = NSNotificationCenter::defaultCenter();
            // SAFETY: the observer is kept for as long as the process runs and has this selector; the names are constants.
            unsafe {
                for name in [
                    NSCurrentLocaleDidChangeNotification,
                    NSSystemTimeZoneDidChangeNotification,
                    NSSystemClockDidChangeNotification,
                    NSCalendarDayChangedNotification,
                    UIApplicationSignificantTimeChangeNotification,
                    // The clock can be switched between 12 and 24 hours while the application is behind others.
                    UIApplicationWillEnterForegroundNotification,
                ] {
                    center.addObserver_selector_name_object(&observer, sel!(regionDidChange:), Some(name), None);
                }
            }
            observer
        });
    });
}

fn tell() {
    let locale = NSLocale::currentLocale();
    let pattern = |template| {
        NSDateFormatter::dateFormatFromTemplate_options_locale(template, 0, Some(&locale)).map_or_else(String::new, |format| format.to_string())
    };
    let numbers = NSNumberFormatter::new();
    numbers.setNumberStyle(NSNumberFormatterStyle::DecimalStyle);
    // What the process read of the time zone when it started is not where the phone is now.
    NSTimeZone::resetSystemTimeZone();
    let of_a_date = pattern(ns_string!("yMd"));
    set_region(Region {
        decimal: numbers.decimalSeparator().to_string().chars().next().unwrap_or('.'),
        grouping: numbers.groupingSeparator().to_string().chars().next(),
        groups_in_twos: numbers.secondaryGroupingSize() == 2,
        // Counted from 1, which is a Sunday.
        first_weekday: ((NSCalendar::currentCalendar().firstWeekday() + 5) % 7) as u8,
        is_24_hour: !pattern(ns_string!("j")).contains('a'),
        date_order: DateOrder::of_pattern(&of_a_date),
        date_sign: of_a_date.chars().find(|c| matches!(c, '/' | '.' | '-')).unwrap_or('/'),
        utc_offset_minutes: (NSTimeZone::localTimeZone().secondsFromGMT() / 60) as i32,
    });
}
