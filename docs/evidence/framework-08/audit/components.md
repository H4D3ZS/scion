# UI component catalogue: native or custom

Source audit of `feat/scion-stability-04` at `6bed49e`. Read-only: nothing was built, run or put on a
device. Anything the source cannot settle is marked **UNVERIFIED**. The "iOS / Android equivalent"
columns name OS APIs from platform knowledge; every claim about Scion is cited.

**Classes**

| Class | Meaning here |
|---|---|
| NATIVE-BACKED | The OS control or view for this role does the work on both platforms. |
| PARTIALLY-NATIVE | A native control does the core, but part of the role is drawn or managed by Scion, or only one platform or path is native. |
| CUSTOM | Composed from generic views, and neither OS SDK has a dedicated control for the role. |
| MISSING-NATIVE-INTEGRATION | At least one OS SDK ships a dedicated control or system presentation for this role, and the component does not use it. |

"OS SDK" means UIKit and `android.*`. Android equivalents marked † need AndroidX or Material
Components, which the runner does not bundle (`Mounter:1005`, `virtualize.rs:17-18`).

**Short paths.** `components.rs`, `controls.rs`, `kit/`, `blocks/` and other bare UI files are in
`crates/scion-ui/src/`. `runtime.rs` and `mutation.rs` are in `crates/scion-core/src/`. `mounter.rs`,
`mounter/` are in `crates/scion-ios/src/`. `Mounter` is
`templates/android-runner/src/dev/scion/runner/ScionViewMounter.java`; `Controls` is
`ScionControls.java` beside it.

**Reading "Mounts".** Names are `WidgetKind`s; section 1.1 gives the native view behind each one.
`Icon` always means `Image` (`icon.rs:81-83`). `overlay` means a `View` flagged as an overlay
(`runtime.rs:2839-2851`). A struct and its shorthand function share a row when the shorthand only
calls the struct.

## 1. Classification table

### 1.1 Primitives on `UiContext` (`runtime.rs`)

| Component | file:line | Mounts (iOS / Android) | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `screen` | runtime.rs:2769 | `Screen`: `UIView` (mounter.rs:1345) / `FrameLayout` subclass (Mounter:1229) | `UIView` | `FrameLayout` | NATIVE-BACKED |
| `view` | runtime.rs:2830 | `View`: `UIView` (mounter.rs:1345) / `FrameLayout` subclass (Mounter:1229) | `UIView` | `FrameLayout` | NATIVE-BACKED |
| `vstack`, `hstack` | runtime.rs:2774, 2779 | `View`; position comes from taffy | `UIStackView` | `LinearLayout` | PARTIALLY-NATIVE (native container, Scion layout by design) |
| `zstack` | runtime.rs:2812 | `View` | none | `FrameLayout` | PARTIALLY-NATIVE (same) |
| `adaptive_stack`, `readable_container` | runtime.rs:2786, 2800 | `View` | `UIStackView`, readable content guide | `LinearLayout` | PARTIALLY-NATIVE (same) |
| `auto_grid` | runtime.rs:2817 | `View` | `UICollectionView` compositional layout | `GridLayout` | PARTIALLY-NATIVE (same) |
| `overlay` | runtime.rs:2839 | `View`: `ScionOverlayView` (mounter.rs:1342) / same `FrameLayout`, brought to front with 24dp elevation (Mounter:1010-1021) | `UIPresentationController` | `Dialog` | MISSING-NATIVE-INTEGRATION (in-tree; marked modal for accessibility, runtime.rs:2850) |
| `text`, `reactive_text` | runtime.rs:2957, 2970 | `Text`: **`ScionTextView`, not `UILabel`** (mounter.rs:1348, mounter/async_text.rs:58-64, 323) / `TextView` (Mounter:1245) | `UILabel` | `TextView` | PARTIALLY-NATIVE (see 2.3) |
| `button` | runtime.rs:2982 | `Button`: `UIButton` subclass with its own title view (mounter.rs:1349, mounter/button.rs:34-40) / `Button`, background and state animator removed (Mounter:1249-1260) | `UIButton` | `Button` | NATIVE-BACKED |
| `text_input` | runtime.rs:2997 | `TextInput`: `UITextField` (mounter.rs:1364), or a text view when multiline (1354-1362) / `EditText` (Mounter:1264) | `UITextField` | `EditText` | NATIVE-BACKED |
| `rich_text_input` | runtime.rs:3014 | `RichTextInput`: `UITextView` (mounter.rs:1421) / multi-line `EditText` (Mounter:1319) | `UITextView` | `EditText` | NATIVE-BACKED |
| `scroll_view` | runtime.rs:2939 | `ScrollView`: `UIScrollView` subclass (mounter.rs:1375) / `ScrollView` or `HorizontalScrollView` subclass (Mounter:1275, 3266) | `UIScrollView` | `ScrollView`, `HorizontalScrollView` | NATIVE-BACKED |
| `lazy_list`, `lazy_list_templated` | runtime.rs:3102, 3111 | `LazyList`: an empty scroll view; **no host builds rows** (see 2.4) | `UICollectionView` | `ListView`; `RecyclerView` † | MISSING-NATIVE-INTEGRATION |
| `image` | runtime.rs:3136 | `Image`: `UIImageView` (mounter.rs:1402) / `ImageView` (Mounter:1351) | `UIImageView` | `ImageView` | NATIVE-BACKED |
| `switch` | runtime.rs:2915 | `Switch`: `UISwitch` subclass (mounter/control.rs:78-85) / `android.widget.Switch` subclass with Scion thumb and track (Controls:239-241) | `UISwitch` | `Switch` | NATIVE-BACKED |
| `slider` | runtime.rs:2905 | `Slider`: `UISlider` subclass (mounter/control.rs:37-44) / `SeekBar` subclass with Scion drawables (Controls:150) | `UISlider` | `SeekBar` | NATIVE-BACKED |
| `spinner` | runtime.rs:2924 | `Spinner`: `UIActivityIndicatorView` (mounter/control.rs:218-225) / indeterminate `ProgressBar` (Controls:50-54) | `UIActivityIndicatorView` | `ProgressBar` | NATIVE-BACKED |
| `progress_bar` | runtime.rs:2869 | `ProgressBar`: `UIProgressView` (mounter.rs:1408) / horizontal `ProgressBar` (Mounter:1288) | `UIProgressView` | `ProgressBar` | NATIVE-BACKED (gaps in 2.2) |
| `shimmer` | runtime.rs:2930 | `Shimmer`: `UIView` over `CAGradientLayer` (mounter.rs:88-103) / `FrameLayout` with a pulsing foreground (Mounter:1296-1311) | none | none | CUSTOM |
| `web_view` | runtime.rs:3032 | `WebView`: `WKWebView` (mounter.rs:1416) / `WebView` (Mounter:1313) | `WKWebView` | `WebView` | NATIVE-BACKED |
| `platform_view`, `platform_view_with` | runtime.rs:3052, 3074 | `PlatformView`: clipping container for a host-registered view (mounter.rs:1432, Mounter:1331) | any `UIView` | any `View` | NATIVE-BACKED |
| `metal_surface` | runtime.rs:3150 | `MetalSurface`: `CAMetalLayer` view (mounter.rs:1401) / `SurfaceView` (Mounter:1347) | `CAMetalLayer` | `SurfaceView` | NATIVE-BACKED |

### 1.2 `components.rs`

| Component | file:line | Mounts | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `button()` | components.rs:227 | `Button` (258) | `UIButton` | `Button` | NATIVE-BACKED |
| `Button` (struct) | components.rs:56 | tappable `View` + `Spinner` + `Icon` + `Text` (169-218); **no `Button` node** | `UIButton` configuration (image, activity indicator) | `Button` with compound drawable | MISSING-NATIVE-INTEGRATION |
| `chip` | components.rs:285 | `Button` (292) | `UIButton` | `Button`; `Chip` † | NATIVE-BACKED |
| `SearchBar`, `search_field` | components.rs:308, 430 | `View` pill + `Icon` + `TextInput` + tappable clear `View`; `Button` for Cancel (353-419) | `UISearchBar`, `UISearchController`, `UISearchTextField` | `SearchView` | PARTIALLY-NATIVE |
| `text_field` | components.rs:440 | `View` + `Text` + `TextInput` (449-452, 482) | `UITextField` | `EditText` | NATIVE-BACKED |
| `card` | components.rs:505 | `View` (510) | none | `CardView` † | CUSTOM |
| `empty_state` | components.rs:519 | `View` + `Icon` + `Text` (530-538) | `UIContentUnavailableView` (iOS 17, display only) | none | CUSTOM |
| `app_bar` | components.rs:550 | `View` + `Text` (570-599) | `UINavigationBar` | `Toolbar`; `MaterialToolbar` † | MISSING-NATIVE-INTEGRATION |
| `app_bar_with_back` | components.rs:555 | as above + tappable `View` with `Icon` and `Text` (572-592) | `UINavigationBar` back item | `Toolbar` navigation icon | MISSING-NATIVE-INTEGRATION |
| `large_title_bar` | components.rs:609 | `View` holding the next two (617-620) | `prefersLargeTitles` | `CollapsingToolbarLayout` † | MISSING-NATIVE-INTEGRATION |
| `large_title_compact` | components.rs:630 | `View` + `Text`, opacity from the scroll signal (637-647) | inline `UINavigationBar` title | `Toolbar` title | MISSING-NATIVE-INTEGRATION |
| `large_title_display` | components.rs:658 | `Text`, faded and hidden by the scroll signal (664-675) | large title | `CollapsingToolbarLayout` † | MISSING-NATIVE-INTEGRATION |
| `tab_dock`, `TabDock` | components.rs:707, 1172 | glass `View` + tappable `View` items with `Icon` and `Text` (718-788) | `UITabBar` | `BottomNavigationView` † | MISSING-NATIVE-INTEGRATION (iOS background is a native material, see 2.1) |
| `stepper` | components.rs:794 | `View` + two `Button` + `Text` (801-826) | `UIStepper` | none (`NumberPicker` is a wheel) | MISSING-NATIVE-INTEGRATION (iOS) |
| `badge` | components.rs:837 | `Text` (844) | none (bar item badges only) | `BadgeDrawable` † | CUSTOM |
| `avatar` | components.rs:854 | `View` + `Text` (861-865) | none | none | CUSTOM |
| `avatar_reactive` | components.rs:879 | `View` + `Text` (885-889) | none | none | CUSTOM |
| `ListRow` | components.rs:906 | tappable `View` + `Icon` + `Text` (985-1027) | `UITableViewCell` (only inside a table) | none | CUSTOM |
| `list_row` | components.rs:1040 | tappable `View` + `Icon` + `Text` (1049-1056) | same | none | CUSTOM |
| `divider` | components.rs:1074 | `View` (1075) | none | none (`ListView` divider only) | CUSTOM |
| `divider_labeled` | components.rs:1083 | `View` + `Text` (1089-1101) | none | none | CUSTOM |
| `sticky_bar` | components.rs:1110 | `View` (1115) | `UIToolbar` is the nearest; it takes bar items, not free content | `BottomAppBar` † | CUSTOM |
| `swatch` | components.rs:1137 | `Button` with an empty title (1145) | `UIButton` (`UIColorWell` opens a picker, a different role) | `Button` | NATIVE-BACKED |
| `skeleton` | components.rs:1157 | `Shimmer` (1163) | none | none | CUSTOM |
| `StatusBanner`, `status_banner` | components.rs:1244, 1371 | `View` + `Icon` + `Text`, tappable `View` to dismiss (1324-1354) | none | none | CUSTOM |
| `Toast`, `toast` | components.rs:1382, 1459 | `View` + `Icon` + `Text` + tappable `View` (1412-1431) | none | `Toast` (text only); `Snackbar` † | CUSTOM |
| `toast_host` (state: `ToastQueue`, 1499) | components.rs:1617 | `View` + `Text` + `Button` + tappable `View` (1623-1692) | none | `Snackbar` † | CUSTOM |
| `BottomSheet::mount`, `bottom_sheet` | components.rs:1774, 1914 | `overlay` + `View` surface (1800-1830, 1856-1902) | `UISheetPresentationController` | `Dialog` at the bottom; `BottomSheetDialog` † | MISSING-NATIVE-INTEGRATION |
| `BottomSheet::mount_content` | components.rs:1840 | `View` surface tagged `scion:sheet` (1846, 1902) | hosted by a real sheet when `PresentSheet` fires (mounter.rs:2241-2261) | none; the op is only logged (Mounter:954-963) | PARTIALLY-NATIVE (iOS only) |
| `AlertDialog`, `alert_dialog` | components.rs:1928, 2058 | `overlay` + `View` + `Text` + `Button` (2003-2048) | `UIAlertController` | `AlertDialog` | MISSING-NATIVE-INTEGRATION |
| `SegmentedControl`, `segmented_control` | components.rs:2079, 2199 | `View` track and thumb + one `Button` per segment (2105-2175) | `UISegmentedControl` | `RadioGroup`; `MaterialButtonToggleGroup` † | MISSING-NATIVE-INTEGRATION |
| `Carousel`, `carousel` | components.rs:2211, 2353 | paged `ScrollView` + drawn dots (2255-2336) | `UIPageViewController`, `UIPageControl` | `ViewPager2` † | PARTIALLY-NATIVE |
| `ToggleSwitch`, `toggle_switch` | components.rs:2366, 2440 | tappable `View` + `Text` + drawn track and thumb (2391-2435); **no `Switch` node** | `UISwitch` | `Switch` | MISSING-NATIVE-INTEGRATION |
| `Checkbox`, `checkbox` | components.rs:2451, 2519 | tappable `View` + `Icon` + `Text` (2476-2514) | none | `CheckBox` | MISSING-NATIVE-INTEGRATION (Android) |
| `PasswordField`, `password_field` | components.rs:2530, 2657 | `TextInput` with the secure trait (2583-2609) + tappable eye `View` (2619-2648); iOS sets `secureTextEntry` (mounter.rs:2363-2380), Android a password input type (Mounter:3092) | `UITextField` | `EditText` | NATIVE-BACKED |
| `TextArea`, `text_area` | components.rs:2669, 2773 | multiline `TextInput` + optional counter `Text` (2730-2762) | `UITextView` | `EditText` | NATIVE-BACKED |
| `FormField`, `form_field` | components.rs:2788, 2892 | `View` + `Text` around the caller's control (2836-2883) | none | `TextInputLayout` † | CUSTOM |
| `MediaCard`, `media_card` | components.rs:2909, 2984 | `View` (2953-2973) | none | `CardView` † | CUSTOM |
| `ProductCard`, `product_card` | components.rs:2998, 3255 | `View` + `Icon` + `Text` (3124-3245) | none | none | CUSTOM |
| `StatTile`, `stat_tile` | components.rs:3270, 3372 | `View` + `Text` + `Icon` (3331-3361) | none | none | CUSTOM |
| `ProgressBar::mount`, `progress_bar` | components.rs:3439, 3541 | `View` + `Text` + **native `ProgressBar`** (3475) | `UIProgressView` | `ProgressBar` | NATIVE-BACKED |
| `ProgressBar::mount_reactive` | components.rs:3490 | `View` track + `View` fill resized by percent (3518-3532); **no `ProgressBar` node** | `UIProgressView` | `ProgressBar` | MISSING-NATIVE-INTEGRATION |

### 1.3 `controls.rs`

| Component | file:line | Mounts | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `action_sheet` | controls.rs:60 | `overlay` + `View` + `Text` + `Button` (68-119) | `UIAlertController` (action sheet) | `AlertDialog` item list | MISSING-NATIVE-INTEGRATION |
| `progress_ring` | controls.rs:160 | `View` + `Text`; arc drawn by `MotionKind::Arc` (170-213) | none | `CircularProgressIndicator` † | CUSTOM |
| `avatar_stack` | controls.rs:218 | `View` + `Text` (234-267) | none | none | CUSTOM |
| `otp_pin_input` | controls.rs:278 | transparent `TextInput` over drawn digit boxes (293-329) | none (`UITextField` one-time-code content type) | none (`EditText` autofill hint) | PARTIALLY-NATIVE |
| `radio_group` | controls.rs:337 | tappable `View` rows with drawn dots + `Text` (344-392) | none | `RadioGroup`, `RadioButton` | MISSING-NATIVE-INTEGRATION (Android) |
| `select_picker` | controls.rs:401 | tappable `View` header + inline option `View`s (413-464) | `UIPickerView`, `UIButton` with `UIMenu` | `Spinner` | MISSING-NATIVE-INTEGRATION |
| `date_picker_row` | controls.rs:637 | tappable `View` + horizontal `ScrollView` of 14 day chips (647-683) | `UIDatePicker` | `DatePickerDialog` | MISSING-NATIVE-INTEGRATION |
| `time_picker` | controls.rs:748 | `View` + `Text` + `Button` steppers, AM/PM and quarter picks (755-887) | `UIDatePicker` (time) | `TimePickerDialog` | MISSING-NATIVE-INTEGRATION |
| `calendar_picker` | controls.rs:900 | calls `calendar_picker_marked` (906) | `UICalendarView` (iOS 16), `UIDatePicker` inline | `CalendarView`, `DatePicker` | MISSING-NATIVE-INTEGRATION |
| `calendar_picker_marked` | controls.rs:911 | 42 tappable `View` cells + `Text` + dot `View` (922-1078) | `UICalendarView` decorations | none with per-day marks | MISSING-NATIVE-INTEGRATION (iOS) |

### 1.4 `kit/`

| Component | file:line | Mounts | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `accordion` | kit/accordion.rs:36 | tappable `View` headers + clipped `View` bodies (48-107) | none (outline disclosure only inside `UICollectionView`) | none (`ExpandableListView` is list-only) | CUSTOM |
| `breadcrumb` | kit/breadcrumb.rs:19 | `View` + `Text` + `Icon` (28-62) | none | none | CUSTOM |
| `command_palette` | kit/command_palette.rs:72 | `overlay` + `TextInput` + `ScrollView` + tappable `View` rows (96-183, 201) | none with search (`UIMenu` has none) | none | CUSTOM (its field and scroller are native) |
| `data_table` | kit/data_table.rs:66 | `TextInput` filter + `View`/`Text` cells, built twice: wide and card layouts (76-193) | none | none (`TableLayout` is layout only) | CUSTOM |
| `navigation_bar` | kit/navigation_bar.rs:17 | `View` + `Icon` + `Text`, drawn sliding indicator (28-91) | `UITabBar` | `BottomNavigationView` † | MISSING-NATIVE-INTEGRATION |
| `popover` | kit/popover.rs:21 | `overlay` + `View`, placed by `anchored_to` (29-39) | `UIPopoverPresentationController` | `PopupWindow` | MISSING-NATIVE-INTEGRATION |
| `dropdown_menu` | kit/popover.rs:98 | `popover` + tappable `View` rows (108-147) | `UIMenu`, `UIContextMenuInteraction` | `PopupMenu` | MISSING-NATIVE-INTEGRATION |

### 1.5 `blocks/`

| Component | file:line | Mounts | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `status_pill` | blocks/mod.rs:82 | `Text` | none | none | CUSTOM |
| `icon_button` | blocks/mod.rs:98 | tappable `View` + `Icon`; no `Button` node | `UIButton` with image | `ImageButton` | MISSING-NATIVE-INTEGRATION |
| `message_bubble` | blocks/chat.rs:85 | `View` + `Text` + `Icon` (104-149) | none | none | CUSTOM |
| `message_media_bubble` | blocks/chat.rs:164 | `View` + media tile + `Text` (178-213) | none | none | CUSTOM |
| `chat_input_dock` | blocks/chat.rs:227 | multiline `TextInput` (240) + tappable `View` for attach and send (235, 255-283) | `UITextView` in an input accessory view | `EditText` | PARTIALLY-NATIVE |
| `conversation_row` | blocks/chat.rs:314 | `View` + avatar + `Text` (326-391) | none (table cell only) | none | CUSTOM |
| `swipeable_conversation_row` | blocks/chat.rs:405 | `conversation_row` in `swipe_action_row` (414) | `UISwipeActionsConfiguration` (tables and collections only) | none | CUSTOM |
| `typing_indicator` | blocks/chat.rs:425 | `View` dots (431-441) | none | none | CUSTOM |
| `listing_card` | blocks/commerce.rs:71 | `View` + `Icon` + `Text` + `ScrollView` of swatches (115-267) | none | none | CUSTOM |
| `listing_card_with_detail` | blocks/commerce.rs:86 | same, with a hero key (96-97) | none | none | CUSTOM |
| `hero_carousel` | blocks/commerce.rs:327 | paged `ScrollView` + `Button` CTA + drawn dots (338-431) | `UIPageViewController`, `UIPageControl` | `ViewPager2` † | PARTIALLY-NATIVE |
| `filter_chip_rail` | blocks/commerce.rs:449 | `ScrollView` + `Button` per chip (456-483) | `UIScrollView`, `UIButton` | `HorizontalScrollView`, `Button` | NATIVE-BACKED |
| `price_breakdown_card` | blocks/commerce.rs:520 | `View` + `Text` (530-559) | none | none | CUSTOM |
| `order_timeline` | blocks/commerce.rs:591 | `View` + `Icon` + `Text` (599-677) | none | none | CUSTOM |
| `review_summary` | blocks/commerce.rs:714 | `View` + `Text` + star `Icon`s (717-778) | none | none for the whole; `RatingBar` for the star row | CUSTOM |
| `sticky_checkout_bar` | blocks/commerce.rs:789 | `View` + `Text` + `button()` (799-812) | none | none | CUSTOM |
| `booking_slot_picker` | blocks/commerce.rs:856 | `ScrollView` of drawn day chips + `Button` per open slot (865-920) | none for slots | none for slots | PARTIALLY-NATIVE |
| `product_detail` (state: `ProductDetail`, 954) | blocks/commerce.rs:1017 | `overlay` + `View` sheet (1025-1084) | `UISheetPresentationController` | `Dialog`; `BottomSheetDialog` † | MISSING-NATIVE-INTEGRATION |
| `metric_card` | blocks/dashboard.rs:128 | `View` + `Text` + `Icon`; sparkline by `MotionKind::VectorPath` (145-188) | none | none | CUSTOM |
| `activity_ledger_row` | blocks/dashboard.rs:222 | `View` + `Icon` + `Text` (229-261) | none | none | CUSTOM |
| `data_list_card` | blocks/dashboard.rs:275 | `View` + `Text` + `Button` (285-307) | none | none | CUSTOM |
| `key_value_row` | blocks/dashboard.rs:321 | `View` + `Text` (330-339) | none | none | CUSTOM |
| `story_rail` | blocks/social.rs:73 | `ScrollView` + tappable `View` items (80-153) | none | none | CUSTOM |
| `media_collage`, `media_collage_with_lightbox` | blocks/social.rs:251, 261 | `View` tiles + `Icon` (204-226, 280-344) | none | none | CUSTOM |
| `media_lightbox` (state: `Lightbox`, 353) | blocks/social.rs:423 | `overlay` + `View` pages + `icon_button` (431-483) | none for in-memory pages (`QLPreviewController` needs files) | none | CUSTOM |
| `post_card`, `post_card_with_lightbox` | blocks/social.rs:571, 583 | `View` + `Text` + `Button` + tappable `View` (606-736) | none | none | CUSTOM |
| `comment_thread` | blocks/social.rs:917 | `View` + `Text` + `Button` (816-909, 923) | none | none | CUSTOM |
| `reaction_pill_bar` | blocks/social.rs:935 | tappable `View` + `Icon` + `Text` (945-977) | none | none | CUSTOM |
| `profile_cover` | blocks/social.rs:1007 | `View` with a gradient (1008-1012) | none | none | CUSTOM |
| `profile_header` | blocks/social.rs:1020 | `View` + `Text` + two `button()` (1028-1120) | none | none | CUSTOM |
| `composer_bar` | blocks/social.rs:1128 | tappable `View` + `Text` + `Icon` (1135-1185) | none | none | CUSTOM |

### 1.6 Other files in scope

| Component | file:line | Mounts | iOS equivalent | Android equivalent | Class |
|---|---|---|---|---|---|
| `bar_chart` | charts.rs:45 | `View` bars + `Text` (68-150) | none in UIKit (Swift Charts is SwiftUI) | none | CUSTOM |
| `line_chart` | charts.rs:202 | `View` layers drawn by `MotionKind::VectorPath` + `Text` (235-344) | same | none | CUSTOM |
| `donut_chart` | charts.rs:378 | `View` layers drawn by `MotionKind::Arc` + `Text` (406-509) | same | none | CUSTOM |
| `Icon` | icon.rs:45 | `Image`: SF Symbol (mounter.rs:2153-2160) / `ImageView` with the bundled `ScionSymbol` drawable (Mounter:3711-3717) | `UIImage(systemName:)` | `ImageView`; Android has no system symbol set | NATIVE-BACKED |
| `rich_text`, `reactive_rich_text` | rich.rs:130, 137 | `Text` with encoded spans: a hosted `UILabel` (mounter/async_text.rs:18-19) / `TextView` | `UILabel` | `TextView` spans | NATIVE-BACKED |
| `sale_price` | rich.rs:152 | `rich_text` (170) | `UILabel` | `TextView` | NATIVE-BACKED |
| `markdown_view` | markdown.rs:394 | `View` + `Text` + `Button` (401-548, 561-579) | none (`AttributedString` parses inline Markdown only) | none | CUSTOM |
| `diff_view` | markdown.rs:654 | `View` + `Text` + `Button` hunk headers (674-749) | none | none | CUSTOM |
| `styled_text`, `reactive_styled_text` | typography.rs:286, 295 | `Text` (291, 300) | `UILabel` | `TextView` | PARTIALLY-NATIVE (as `text`) |
| `virtual_list` | virtualize.rs:139 | `ScrollView` + recycled `View` cells (86-131, 148) | `UICollectionView` | `ListView`; `RecyclerView` † | PARTIALLY-NATIVE |
| `virtual_grid` | virtualize.rs:163 | same recycler, one `View` row per slot (184-217) | `UICollectionView` | `GridView`; `RecyclerView` † | PARTIALLY-NATIVE |
| `virtual_list_with_end_reached` | virtualize.rs:224 | same recycler (254) | same | same | PARTIALLY-NATIVE |
| `virtual_list_variable` | virtualize.rs:363 | `ScrollView` + recycled `View` cells (422-458) | same | same | PARTIALLY-NATIVE |
| `sectioned_virtual_list` | virtualize.rs:558 | the above + a drawn sticky header (585-637) | pinned section headers | none in the SDK | PARTIALLY-NATIVE |
| `.touch_feedback`, `.touch_feedback_style` | physics.rs:92, 95 | modifier. Ripple is `RippleDrawable` on Android (Mounter:1819-1828); compress and bloom are drawn (1830) | none | `RippleDrawable` | PARTIALLY-NATIVE |
| `.rubber_band_drag` | physics.rs:99 | modifier, `MotionKind::RubberBand` (121) | none outside scroll views | none | CUSTOM |
| `.predictive_back` | physics.rs:103 | modifier. `UIScreenEdgePanGestureRecognizer` (mounter/feedback.rs:410, 500) / `OnBackAnimationCallback` on API 34 (`ScionActivity.java:83-86`) | `interactivePopGestureRecognizer` | predictive back | PARTIALLY-NATIVE |
| `.anchored_to` | physics.rs:107 | modifier, `MotionKind::Anchor` (135) | see `popover` | see `popover` | CUSTOM |
| `.shader` | shader.rs:111 | modifier: Metal, or AGSL on Android 13+ (shader.rs:3-5) | none | none | CUSTOM |
| `.hero`, `morph` | hero.rs:42, 61 | modifier, `MotionKind::Hero` (77) | zoom transition between view controllers (iOS 18) | shared elements between activities | CUSTOM |

`tonal.rs` exposes color math only (`Palette`, `seed_chroma`, `legible_tone`; tonal.rs:14, 112, 120).
It mounts nothing, so it has no row. `SpringTracker` (physics.rs:34) is likewise a value type.

### 1.7 Public components outside the requested files

Listed so the catalogue is complete.

| Component | file:line | Mounts | OS equivalent (iOS / Android) | Class |
|---|---|---|---|---|
| `nav_rail` | adaptive.rs:95 | `View` + `Icon` + `Text` (108-161) | `UITabBarController` sidebar (iPadOS 18) / `NavigationRailView` † | MISSING-NATIVE-INTEGRATION (iPadOS) |
| `adaptive_nav` | adaptive.rs:178 | builds both `nav_rail` and `tab_dock`; size class hides one (197-214) | adaptive `UITabBarController` / † | MISSING-NATIVE-INTEGRATION |
| `RouterHost::mount` | router_host.rs:220 | screens in one view tree; `PushRoute`/`PopRoute` are only logged on iOS (mounter.rs:1242-1247) | `UINavigationController` / `Fragment` back stack | MISSING-NATIVE-INTEGRATION |
| `RouterHost::mount_with_tabs` | router_host.rs:430 | the above + `tab_dock` (452) | `UITabBarController` / † | MISSING-NATIVE-INTEGRATION |
| `pull_to_refresh` | motion.rs:551 | `ScrollView` (557); `UIRefreshControl` (mounter/motion.rs:197-205) / **no refresh control** (Mounter:1004-1008, 4396) | `UIRefreshControl` / `SwipeRefreshLayout` † | PARTIALLY-NATIVE (iOS only) |
| `swipe_action_row` | motion.rs:348 | `View`s with a native pan tracker (358-404) | table and collection rows only / none | CUSTOM |
| `parallax_scroll_header`, `ParallaxHeader` | motion.rs:414, 434 | `ScrollView` + `View` (479-543) | none / `CollapsingToolbarLayout` † | CUSTOM |
| `animated_counter`, `like_burst` | motion.rs:223, 246 | `Text`; `View` + `Icon` + `Text` | none / none | CUSTOM |
| `Modal` | ergonomics.rs:278 | `overlay` + `View` (313-329) | modal view controller / `Dialog` | MISSING-NATIVE-INTEGRATION |
| `Row`, `Column`, `Stack`, `Spacer` | ergonomics.rs:46, 60, 74, 88 | `View` | as `hstack`, `vstack`, `zstack` | PARTIALLY-NATIVE |
| `Pressable` | ergonomics.rs:122 | `View` with a button role (130-135) | `UIControl` / clickable `View` | CUSTOM |
| `ScrollView`, `VirtualList`, `VirtualGrid` | ergonomics.rs:142, 179, 224 | wrap `scroll_view`, `virtual_list`, `virtual_grid` | as those | as those |
| `PageScaffold`, `AdaptiveScaffold`, `MasterDetail`, `ReadableContainer`, `ResponsiveGrid` | responsive.rs:345, 843, 664, 792, 174 | `Screen`, `View`, `ScrollView` | `UISplitViewController` for `MasterDetail` / `SlidingPaneLayout` † | CUSTOM |
| `composer_dock` | composer.rs:32 | `Button` + `TextInput` (46-162) | `UITextField` / `EditText` | PARTIALLY-NATIVE |
| `Field::mount`, `Field::mount_password` | validate.rs:256, 267 | `FormField` + `TextInput` | `UITextField` / `EditText` | NATIVE-BACKED |
| `.glass`, `.glass_blur` | chrome.rs:55, 58 | `UIGlassEffect` or `UIBlurEffect` view (mounter.rs:1595-1630) / tag not delivered, plain `FrameLayout` | `UIVisualEffectView` / `RenderEffect` | PARTIALLY-NATIVE (iOS only) |
| `ScionPerfOverlay` | perf.rs:20 | host HUD outside taffy (perf.rs:3-4) | none / none | CUSTOM |

## 2. The suspected duplications, checked

### 2.1 Verdict per item

| Suspect | Real? | Finding |
|---|---|---|
| `toggle_switch` vs `cx.switch` | **Yes: two switches** | `ToggleSwitch` draws a 52x32 track and 26pt thumb and never builds a `Switch` node (components.rs:2399-2425). It is announced as a plain button with no on/off state (2427-2428), although `A11yRole::Switch` and `A11yState::checked` exist (mutation.rs:359-360, `crates/scion-core/src/control.rs:102`). No file in `crates/scion-ui/src` calls `cx.switch`. |
| `progress_bar` struct vs `cx.progress_bar` | **Half** | `ProgressBar::mount` wraps the native primitive (components.rs:3475). `mount_reactive` draws a second bar (3518-3532). |
| `segmented_control` | Yes | No `UISegmentedControl` in the repo. Segments are native `Button`s with a drawn thumb (components.rs:2107-2175). |
| `checkbox`, `radio_group` | Android only | iOS has no such controls. Both use the button role (components.rs:2507, controls.rs:383). `checkbox` publishes no checked state; `radio_group` publishes `selected` (controls.rs:385). |
| `bottom_sheet` vs `PresentSheet` | **Yes: draws its own overlay** | `mount` uses `cx.overlay` (components.rs:1800). `PresentSheet` is emitted only by the router (`crates/scion-router/src/lib.rs:744`). See 2.5. |
| `action_sheet` | Yes | Draws its own overlay (controls.rs:68). |
| `alert_dialog` | Yes | Draws its own overlay (components.rs:2003). |
| `date_picker_row`, `calendar_picker`, `time_picker` | Yes | No `UIDatePicker` or `DatePickerDialog` in the repo. Month and weekday names are hardcoded English (controls.rs:537, 543-554, 966), the week starts on Monday (979-988), and `time_picker` always shows a 12-hour clock (763). The OS pickers follow the locale. |
| `select_picker` | Yes | Expands an inline list (controls.rs:431-464). |
| `search_field`, `SearchBar` | Partly | The field is native; pill, clear button and Cancel are Scion's (components.rs:353-419). It never sets a Search return key, unlike `command_palette` (kit/command_palette.rs:121). |
| `stepper` | iOS only | Two native buttons and a label (components.rs:802-826). |
| `tab_dock`, `nav_rail`, `adaptive_nav` | Yes | Items are tappable views (components.rs:726-770). On iOS the dock background is a real system material (mounter.rs:1595-1630). |
| `tab_dock` vs `navigation_bar` | **Yes: two custom tab bars** | Scion ships both, neither native (components.rs:707, kit/navigation_bar.rs:17). |
| `app_bar*`, `large_title_*` | Yes | `View` and `Text`; collapse is computed from a scroll signal (components.rs:644-647, 670-675). |
| `sticky_bar` | **No** | It is a bottom action bar, not a navigation bar (components.rs:1108-1121). |
| `popover`, `dropdown_menu` | Yes | Drawn overlay with native-side anchoring (kit/popover.rs:29-39). |
| `command_palette` | **No** | A searchable modal launcher (kit/command_palette.rs:112-171); neither OS menu API offers search. |
| `carousel` and `scion:paged` | Used on iOS, **dead on Android** | See 2.6. |
| `toast`, `toast_host`, `status_banner` | Android only | **iOS has no native equivalent.** Android's `Toast` has no action or dismiss button; `Snackbar` needs Material. |
| `virtualize` vs cell recycling | Scion recycles on purpose | A fixed pool is rebound in a native scroll view (virtualize.rs:82-131). The stated reasons are no AndroidX and UIKit re-entrancy (17-20). |
| `Button` struct vs `button()` | **Yes (not on the list)** | `button()` mounts a native `Button` (components.rs:258); `Button` mounts a tappable stack (169-218), although its doc comment calls it a "native button" (53). |

`skeleton`/`shimmer`, `progress_ring`, `avatar_stack`, `otp_pin_input` and the charts have no
equivalent in either OS SDK: **KEEP-CUSTOM**.

None of these class names appears anywhere in `crates`, `examples` or `templates` Rust and Java
sources: `UIAlertController`, `UIDatePicker`, `UIPickerView`, `UISegmentedControl`, `UIStepper`,
`UISearchBar`, `UITabBar`, `UINavigationBar`, `UIPageControl`, `UIMenu`, `UIContextMenuInteraction`,
`UICalendarView`, `UITableView`. The Android runner likewise has no `AlertDialog`,
`DatePickerDialog`, `TimePickerDialog`, `PopupMenu`, `PopupWindow`, `SearchView`, `Toast` or
`RecyclerView`.

### 2.2 Native `progress_bar` gaps

- iOS shows indeterminate progress as a still bar at 50% (mounter.rs:2738-2739).
- The accent color is dropped on both platforms. The component passes it as `text_color`
  (components.rs:3480), but the iOS style switch has no `ProgressBar` arm (mounter.rs:2324-2391), and
  Android returns early for views that are not a `TextView` (Mounter:3084-3085).
- A reactive closure cannot drive the native bar: `NodePatch` has no progress setter
  (`crates/scion-core/src/node.rs:1010-1284`); only `Runtime::set_progress` exists (runtime.rs:539).
  That gap is why a native `mount_reactive` is not possible today.

### 2.3 iOS `Text` is not a `UILabel`

Plain text is rasterized with UIKit's text stack on a background queue and set as `layer.contents`
(mounter/async_text.rs:3-9). The reason given is that restyling 20 to 50 `UILabel`s in a theme switch
cost 16 to 23 ms of setter and frame work on an A12. Rich text keeps a real `UILabel` (18-19).
`crates/scion-cli/src/docs.rs:597-598` still lists `cx.text` as a `UILabel`. Button titles use the same view
(mounter/button.rs:1-12).

### 2.4 `lazy_list` has no host

`Runtime::build_lazy_item` (runtime.rs:1153) is the only code that runs a list's item builder, and only
core tests call it (`crates/scion-core/tests/keyed_tests.rs:357`, `core_tests.rs:482`). On
`UpdateListItem` the iOS host creates an empty `UIView` it never attaches (mounter.rs:1228-1241);
Android creates an empty `FrameLayout` it never attaches (Mounter:4247-4259). So a `lazy_list` mounts
an empty scroll view unless the app calls `build_lazy_item` itself. `virtual_list` is the working
alternative. On-device behavior is UNVERIFIED.

### 2.5 `PresentSheet`

- iOS presents a real `UISheetPresentationController`, and moves the first node tagged `scion:sheet`
  into it (mounter.rs:2214-2261, 1650-1655). Detents map only to medium or large, split at 0.85
  (2228-2233).
- `BottomSheet::mount_content` builds that tagged node, but nothing in the repo calls it outside its
  own definition (components.rs:1840).
- No dismissal delegate exists in `crates/scion-ios/src`, so a drag-to-dismiss does not reach the
  router, whose `active_sheet` clears only on `DismissSheet` (`crates/scion-router/src/lib.rs:750-755`).
- `mutation.rs:605-606` and `docs.rs:240` say the native sheet is always empty. On iOS that holds only
  when no tagged node is mounted.
- Android logs the op and presents nothing (Mounter:954-963).

### 2.6 Tags do not reach Android

`.tag()` sets `node.tag` (runtime.rs:3199-3203). Only `test_id` is sent to Android
(runtime.rs:1894-1901, `crates/scion-android/src/pack.rs:760-774`), and `Mounter` compares `scion:paged`
with that `test_id` (Mounter:4013-4017). Consequences:

- **Carousels do not snap to pages on Android.** The snapping code exists (Mounter:3277-3302), but
  neither `Carousel` (components.rs:2257) nor `hero_carousel` (blocks/commerce.rs:388) sets a `test_id`.
- **Accordion bodies are not clipped.** The tag is set (kit/accordion.rs:97) and handled only on iOS
  (mounter.rs:1442-1445); Android containers turn child clipping off (Mounter:1232).
- **`tab_dock` has no glass.** It gets its opaque theme fill (components.rs:788-789), although
  chrome.rs:5-6 promises a translucent surface.

On iOS, `Carousel` also adds a gap between slides (components.rs:2225, 2259), while `UIScrollView` pages
by its own width. Full-width slides should drift by one gap per page. This follows from the source;
the visible effect is UNVERIFIED. `hero_carousel` sets no gap.

### 2.7 Smaller findings

- `otp_pin_input` says autofill and the numeric keyboard "work natively" (controls.rs:276-277). It sets
  no keyboard or content type (322-329), and no such setting exists in either host.
- Some block buttons do nothing when tapped: the post menu, Comment and Share
  (blocks/social.rs:618, 728), Reply (870) and Message (1116). Callers get no handler for them.
- `mutation.rs:38-39` says `Shimmer` is still on Android; the runner animates it (Mounter:1299-1309).
- The Android devtools label a `LazyList` as a `RecyclerView`
  (`crates/scion-android/src/jni_bridge.rs:1931`); it is a `ScrollView` (Mounter:1273-1275).

## 3. Verdicts

### (a) KEEP the custom implementation

**No equivalent in either OS SDK**

- Loading and progress: `shimmer`, `skeleton`, `progress_ring`.
- Identity and labels: `avatar`, `avatar_reactive`, `avatar_stack`, `badge`, `status_pill`, `divider`,
  `divider_labeled`.
- Input: `otp_pin_input` (keep the drawn boxes; the native field underneath needs its content type).
- Data: `bar_chart`, `line_chart`, `donut_chart`, `data_table`, `markdown_view`, `diff_view`.
- Structure: `accordion`, `breadcrumb`, `command_palette`, `sticky_bar`, `form_field`,
  `swipe_action_row`, `parallax_scroll_header`.
- Effects: `.shader`, `.hero`, `.rubber_band_drag`, `.anchored_to`, `animated_counter`, `like_burst`.

**Full styling control is the point**

- Cards and rows: `card`, `MediaCard`, `ProductCard`, `StatTile`, `ListRow`, `list_row`, `empty_state`.
- Every CUSTOM row in `blocks/`.
- `StatusBanner`, `Toast`, `toast_host`: iOS has nothing to adopt, and Android's `Toast` cannot carry
  the action and dismiss buttons.
- `virtual_*`: native scrolling with one shared recycler, a documented decision (virtualize.rs:17-20).
- `text` on iOS: a performance choice with a stated measurement. Correct the docs, not the code.
- `chat_input_dock`, `booking_slot_picker`, `composer_dock`: their inputs, scrollers or buttons are
  already native; the rest is styling.

### (b) GAIN a native-backed alternative beside the custom one

The existing component stays in every case. Android targets are `android.*` only, so none needs a new
dependency. The order is by value against effort, as judged from the source.

| # | Component | iOS target | Android target | Note |
|---|---|---|---|---|
| 1 | `toggle_switch` | `UISwitch` | `Switch` | The primitive exists; only a labelled wrapper over `cx.switch` is missing. |
| 2 | `ProgressBar::mount_reactive` | `UIProgressView` | `ProgressBar` | Needs a progress setter on `NodePatch`, and the tint fix in 2.2. |
| 3 | `alert_dialog` | `UIAlertController` | `AlertDialog` | Needs a new op with a result event. |
| 4 | `action_sheet` | `UIAlertController` | `AlertDialog` items | Can share the op with 3. |
| 5 | `bottom_sheet`, `product_detail`, `Modal` (all over `cx.overlay`) | `UISheetPresentationController`; modal controller | `Dialog` | iOS is half built. Needs a dismissal event and an Android side. |
| 6 | `date_picker_row`, `time_picker`, `calendar_picker*` | `UIDatePicker`, `UICalendarView` | `DatePickerDialog`, `TimePickerDialog`, `CalendarView` | Also fixes localization. |
| 7 | `select_picker`, `dropdown_menu` | `UIMenu` | `Spinner`, `PopupMenu` | |
| 8 | `popover` | `UIPopoverPresentationController` | `PopupWindow` | |
| 9 | `segmented_control` | `UISegmentedControl` | none without Material | iOS only; keep custom on Android. |
| 10 | `Button` struct, `icon_button` | `UIButton` configuration | `Button`, `ImageButton` | `cx.button` has no icon or loading state today. |
| 11 | `checkbox`, `radio_group` | none | `CheckBox`, `RadioButton` | Android only. |
| 12 | `SearchBar` | `UISearchTextField` | `SearchView` | At minimum, set the Search return key. |
| 13 | `carousel`, `hero_carousel` dots | `UIPageControl` | none | First make paging work on Android (2.6). |
| 14 | `stepper` | `UIStepper` | none | iOS only. |
| 15 | `tab_dock`, `navigation_bar`, `nav_rail`, `adaptive_nav`, `mount_with_tabs` | `UITabBar` | none without Material | Must fit taffy's ownership of geometry. |
| 16 | `app_bar*`, `large_title_*`, `RouterHost` | `UINavigationBar` | `Toolbar` | Largest change: screens live in one view tree. |

`lazy_list` is not a styling choice and belongs in neither list. It needs a host that builds its rows,
or removal in favor of `virtual_list`.

Accessibility for components that stay drawn is separate and cheap: `toggle_switch`, `checkbox` and
`radio_group` can publish `A11yRole::Switch`, `Checkbox` or `Radio` with `A11yState::checked`, which both
hosts already accept (mutation.rs:359-364, Mounter:3980-3985).
