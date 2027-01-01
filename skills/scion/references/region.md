### Amounts, dates and hours, as the phone's owner writes them

`scion_core::region` knows how this phone writes numbers (`1,234.50` or `1.234,50`), in which order a date stands, the first day of the
week, whether the day has 24 hours, and which day it is where the phone is. The hosts fill it. Never write `"."`, `","`, `"AM"` or an order
of day and month into a string yourself, and never work out today from `SystemTime`: that is the day in Greenwich.

- `region()` and `today()` are plain values. Read them while a screen is built. When the look or **the text size** changes, at midnight
  and after a flight, the tree is built again over its own state, so what is typed and the open page stay — **except for a value of that
  screen which starts from `today()` or from `region()` itself.** Such a value starts from something else after midnight or in another
  region; the screen then counts as being about something else and is begun afresh, and everything typed on it goes with it. Say
  `cx.restores_over(date)` for that value (`docs/STATE.md`).
- **A number that somebody types is another one in another region**: "1.800" is 1.8 where the point is the decimal sign and 1,800 where it
  stands between thousands. A `Field` with `Rule::number`, `Rule::min` or `Rule::max` keeps the number and changes its signs. Where you read
  the text yourself, say so: `Field::for_number(cx, filled, rules)`, or `cx.restores_number(signal)` right after the hook. Not
  `restores_over`: that keeps the text, and the number becomes another one.
- Read what was typed with the same value: `read_amount("12,50", 2)` is `Some(1250)` in Vienna and `None` in Boston. Keep amounts as whole
  cents. `Rule::number`, `Rule::min`, `Rule::max` and `Field::number` read it that way as well.
- Fill a field with `plain_amount`, which has no sign between thousands.

```rust
use scion::prelude::*;
use scion::scion_core::region::{region, today};

pub fn build_app(rt: &mut Runtime) {
    rt.build(|cx| {
        let theme = Preset::Fintech.resolve(cx);
        let (here, day) = (region(), today());
        PageScaffold::new(theme).mount(cx, move |cx| {
            app_bar(cx, "Lunch", theme);
            cx.text(here.day_month_year(u32::from(day.day), day.month_name(), day.year));
            cx.text(format!("€{}", here.write_amount(1_250, 2)));
            cx.text(here.write_time(12 * 60 + 30));
        });
    });
}

fn main() {
    run_app(build_app);
}
```

In a test, `set_region(Region { decimal: ',', grouping: Some('.'), ..Region::default() })` and
`set_today(Some(CalendarDate::new(2026, 12, 31)))` say where and when it is. Without them it is a neutral region and the day of the clock
in UTC.

Not covered: the names of months in other languages, the place of a currency's sign, and the region in a browser, which has the
neutral one.
