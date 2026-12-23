# temporal

A Kirikiri Z (`krkrz`) plugin exposing a [TC39 Temporal](https://tc39.es/proposal-temporal/)-style API, built on [`temporal_rs`](https://crates.io/crates/temporal_rs) and `krkrz_plugin_base`.

## API

The API follows the standard [Temporal](https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/Temporal) object (see MDN). Except that `valueOf()` is not provided, all other APIs behave the same as documented there (subject to the `toLocaleString` limitations of the selected locale feature below).

## Loading the Plugin

```tjs
Plugins.link("temporal.dll");
```

Linking registers the global `Temporal` object with `Temporal.Instant`, `Temporal.Duration`, `Temporal.Now`, `Temporal.PlainDate`, `Temporal.PlainTime`, `Temporal.PlainYearMonth`, `Temporal.PlainMonthDay`, `Temporal.PlainDateTime` and `Temporal.ZonedDateTime`.

## Cargo Features

Only `locales` is enabled by default; the others are opt-in.

| Feature      | Description |
|--------------|-------------|
| `drop`       | Enables the `impl Drop` of the wrapper types, which logs a message each time an object is dropped (for debugging). |
| `locales` (default) | `toLocaleString` / duration formatting via ICU4X (`icu`). Full-featured, but larger binary. |
| `winlocales` | `toLocaleString` / duration formatting via the Windows NLS API (`GetDateFormatEx`, `GetTimeFormatEx`, `GetDurationFormatEx`). Small binary, no ICU data. Windows only. |

`locales` and `winlocales` are mutually exclusive: enabling both is a compile error, so use `--no-default-features` when enabling `winlocales`. `winlocales` on a non-Windows target is also a compile error. If neither is enabled (`--no-default-features` without `winlocales`), `toLocaleString` returns a "feature is not enabled" error.

## `winlocales` Limitations

Compared with `locales` (ICU), the Windows implementation has these limitations.

### Unsupported options (return an error)

For `toLocaleString`:

- `calendar`
- `numberingSystem`
- `dayPeriod`
- `timeZoneName`
- `fractionalSecondDigits`

For `Duration.toLocaleString`:

- `numberingSystem`
- non-zero `years` / `months` in the duration

### Behavior differences

- **Locale**: only the first tag of a `locales` array is used; there is no locale matching/fallback negotiation (`localeMatcher` / `formatMatcher` are ignored). If `locales` is omitted, the user default locale of Windows is used (not the process/ICU default).
- **Calendar**: always the Gregorian (ISO) fields of the value; non-ISO calendars on a value are not honored.
- **Component options** (`year`, `month`, `day`, `weekday`, `era`, `hour`, `minute`, `second`): the pattern is assembled from the locale's short date pattern (field order and separator). The result may differ from ICU's CLDR patterns, e.g. punctuation and word order for textual months. `narrow` is treated as `short`.
- **`dateStyle` / `timeStyle`**: mapped to the Windows long/short date formats and the default/no-seconds time formats. `full` and `long` are the same, `medium` and `short` are the same for dates.
- **Hour cycle**: `hour12` / `hourCycle` only choose between 12-hour and 24-hour; `h11` is treated as `h12`, `h24` as `h23`.
- **`PlainYearMonth` / `PlainMonthDay`**: use the Windows year-month format / the date pattern builder; styles are only loosely honored.
- **Year range**: Windows date APIs only support years 1601–30827; values outside it return an error.
- **Duration formatting**: numeric only, in the form `d:hh:mm:ss.fffffff` (fields shown depend on the magnitude). `style` and the per-unit style/display options are ignored, so there are no localized unit names (e.g. "2 hours"). `weeks` are folded into days. Precision is limited to 100 ns, up to 7 fractional digits.
