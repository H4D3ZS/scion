# Scion Travel Lab — frozen specification

**Frozen at the commit that adds this file.** FRAMEWORK-07.3 P4 requires the requirements to be
settled before implementation starts and the elapsed time measured from here, so nothing in this
document may be reduced to make a deadline. Scope that is not finished is reported as not finished.

The Finance Lab proved that Scion can carry a dense, data-heavy application. This one is the other
half of what a premium mobile framework has to do: **editorial layout, immersive media, and motion
a finger drives**. Where Finance is tables and numbers, Travel is photographs, collapsing headers,
carousels, parallax and a map.

No network access and no real photography. Every image is generated locally and deterministically
(see *Media*), and every fact about a place is synthetic fixture data written into the application.

## Acceptance (the whole scope, not a subset)

1. **26 functional screens**, listed below. A screen counts as functional when it is reachable by
   navigation from a cold start, renders real data from the application's own store, and its stated
   interactions work.
2. **Local persistence.** Saved places, journeys, itinerary edits, checklists, the taste profile and
   the settings survive a process restart, through `scion::storage`.
3. **Navigation.** A tab root with pushed detail screens, modal sheets, interactive back, and state
   that survives switching tabs. Every screen is reachable from another one.
4. **Forms and validation.** Every form validates per field, shows the first error against the
   field, blocks submission while invalid, and keeps what the user typed.
5. **Search and filtering.** Search spans countries, cities and attractions, with grouped results and
   recent queries; filters narrow by region, season, budget band and interest, from a detented sheet.
6. **Light and dark**, both polished, and both correct when the system appearance changes while the
   app is running. Text over media stays legible in both.
7. **Immersive media.** Edge-to-edge hero media that runs under the status bar, a paged full-screen
   gallery with captions, and a media grid. Images go through the platform image pipeline
   (decode, downsample, cache, fade), not coloured rectangles.
8. **Motion a finger drives.** A collapsing hero header tied to scroll, a parallax hero, snapping
   carousels, a detented bottom sheet, swipe-to-remove rows, press feedback, and a shared element
   between a card and the screen it opens.
9. **Responsive**: usable at 320pt, and at 768pt+ the discovery grid, the comparison screen and the
   journey day list use the width instead of stretching.
10. **Accessibility**: every control has a name and a 44pt target, media has a description, dynamic
    type to 1.5× does not clip or overlap, and the headless audit passes at every audited viewport
    in light and dark, including text over media.
11. **A map screen** that presents a city's attractions as pins, with a selected-pin card, built
    from a platform view where one exists and a drawn fallback where it does not. The fallback is
    labelled as such in the application, not passed off as a map.
12. **Native acceptance**: builds and runs on Android (device-class evidence) with no Gradle files
    in the application, and compiles clean for `aarch64-apple-ios`.

## The 26 screens

### Onboarding (2)
1. **Welcome** — full-bleed hero carousel with page dots, a one-line claim per page, "Start exploring".
2. **Taste** — pick interests (chips, at least one required), travel pace, home region; validated.

### Discover (5)
3. **Discover** — editorial home: a hero feature, a "Trending" snapping carousel, a collections grid,
   and a "Near you" strip.
4. **Search** — debounced, grouped results over countries, cities and attractions, recent queries.
5. **Filters** — a detented sheet: region, season, budget band, interests, trip length.
6. **Collection** — one curated set ("Coastal escapes"), as an editorial list with cover media.
7. **Compare** — two cities side by side: climate, cost, season fit. One column on a phone, two
   from 768pt.

### Places (5)
8. **Country** — hero, a facts strip (language, currency, best season, visa note), its cities, a
   media grid.
9. **City** — a collapsing hero header, overview, highlights carousel, attractions list, a map teaser.
10. **Attraction** — hero gallery, opening hours and price, tips, what is nearby, save.
11. **Gallery** — paged full-screen media with captions and a counter.
12. **Map** — the pins of a city with a selected-pin card (clause 11).

### Saved (3)
13. **Saved** — saved countries, cities and attractions, grouped, swipe to remove.
14. **Lists** — the traveller's own lists: create, rename, delete, add a place to one.
15. **List detail** — one list's places, reorderable, with a cover.

### Journeys (7)
16. **Journeys** — trips with cover media, dates and a countdown.
17. **Journey** — a collapsing header over the trip's days, with totals.
18. **Day** — one day's stops in order: reorder, set a time, write a note.
19. **Add stop** — pick from saved or search, choose a time; validated.
20. **Journey form** — name, dates, travellers, budget; validated.
21. **Checklist** — grouped packing list with its own progress, add and tick items.
22. **Budget** — planned against spent by category, as bars, with a remaining figure.

### System (4)
23. **Documents** — passports, visas and bookings as cards with expiry reminders.
24. **Notifications** — price alerts, visa reminders and trip countdowns; read/unread, swipe to dismiss.
25. **Settings** — appearance (system/light/dark), units, currency, data reset, about with the
    framework version.
26. **Traveller** — the profile: countries visited, a map-less stats strip, badges, taste editing.

## Media

Generated in the application, deterministically, with no network and no committed binaries: a
landscape plate per place (sky gradient, sun or moon, a horizon, and a silhouette band whose shape
comes from the place's seed), written once to the temporary directory as a PNG and loaded through
the platform image pipeline by `file://` URL, exactly as `scion-gallery` does for its stress feed.
Captions and alternative text are written as data beside each plate. No photograph of a real place
appears anywhere, and the report says so.

## Amendments, 2026-12-31

The list of screens and what each has to do stand as they were frozen. Three things changed, by decision of the owner:

- **Photographs instead of generated plates** (*Media*, clause 7). Every picture is a photograph of the place it stands for, taken from
  Wikimedia Commons under CC0, the public domain or CC BY, cut and made smaller, and kept in the package. Who took it and on what
  terms is in `examples/scion-travel/assets/CREDITS.md`, on a page of the application (27, *Photographs*) and under each picture of a
  gallery. A test holds the three to each other.
- **The sights are real** and stand where they are on the earth. Prices, opening hours and how long to allow stay round figures for a
  demonstration, and the page of a sight says so.
- **The map is a map where the platform has one** (clause 11): Apple's, on an iPhone and a Mac. It fetches its own tiles, which is the only
  use of a network. Elsewhere the plan is drawn from the same coordinates, true to scale, and labelled as a plan.

Search is a tab of its own, the fifth, because a new iPhone sets it apart.

## Out of scope

Real network access, real map tiles, booking, accounts, currency conversion rates, offline tile
downloads, OS notifications, and anything requiring a developer account.

## Measurements recorded against this specification (P5)

Screens completed, workflow acceptance, visual acceptance, elapsed development time with framework
time separated from application time, build time, failed builds, human interventions, application
source size, framework-specific boilerplate, binary size, and native performance — kept in
`FRAMEWORK_07_3_REPORT.md`.
