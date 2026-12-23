//! Builds 8 and Done when 6: `settings.toml` in the data folder, read at start and when
//! it changes. It holds the daily limit, batch times, endpoints per source, budget,
//! working hours and notifications. `set <key> <value>` writes one key and refuses a key
//! it does not know, changing nothing.

mod support;

use std::fs;
use std::io::Write;

use ingest::Unwired;
use serde_json::json;
use server::folder;
use server::settings::{self, ClockTime, Review, SetError, Settings, Usd, Weekday};
use support::*;

#[test]
fn the_defaults_hold_every_setting_the_issue_names() {
    let s = Settings::default();
    assert_eq!(s.advisor.daily_limit, 3);
    assert_eq!(
        s.advisor.batch_times,
        vec![
            ClockTime::hm(8, 30),
            ClockTime::hm(13, 0),
            ClockTime::hm(17, 30)
        ]
    );
    assert_eq!(
        s.advisor.review,
        Review::At {
            day: Weekday::Mon,
            time: ClockTime::hm(9, 0)
        },
        "the weekly review: Monday at 09:00"
    );
    assert!(
        !s.notifications.enabled,
        "notifications are off unless you turn them on"
    );
    assert_eq!(s.notifications.due_within_hours, 24);
    assert_eq!(
        s.working_hours.days,
        vec![
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri
        ]
    );
    assert_eq!(
        (s.working_hours.start, s.working_hours.end),
        (ClockTime::hm(9, 0), ClockTime::hm(18, 0))
    );
    assert_eq!(s.budget.daily_usd, Usd::cents(200));
    assert_eq!(s.budget.per_job_usd, Usd::cents(80));
    assert_eq!(
        s.endpoints.get("default").map(String::as_str),
        Some("local")
    );
    assert_eq!(s.endpoints.get("work").map(String::as_str), Some("local"));

    // The file written for you reads back as the defaults.
    assert_eq!(settings::parse(settings::DEFAULT_FILE).unwrap(), s);
}

#[test]
fn a_file_is_read_with_defaults_for_what_it_leaves_out_and_endpoints_per_source() {
    let text = r#"
        [advisor]
        daily_limit = 5

        [endpoints]
        gmail = "hosted"
        work-slack = "employer"
    "#;
    let s = settings::parse(text).unwrap();
    assert_eq!(s.advisor.daily_limit, 5);
    assert_eq!(
        s.advisor.batch_times,
        Settings::default().advisor.batch_times
    );
    assert_eq!(s.endpoints["gmail"], "hosted");
    assert_eq!(s.endpoints["work-slack"], "employer");
}

#[test]
fn a_file_with_an_unknown_key_or_a_wrong_value_is_refused_with_the_key_named() {
    for (text, named) in [
        ("[advisor]\ndaily_limt = 3\n", "advisor.daily_limt"),
        ("[advisr]\ndaily_limit = 3\n", "advisr"),
        ("daily_limit = 3\n", "daily_limit"),
        ("[advisor]\ndaily_limit = -1\n", "advisor.daily_limit"),
        (
            "[advisor]\nbatch_times = [\"9am\"]\n",
            "advisor.batch_times",
        ),
        (
            "[working_hours]\ndays = [\"someday\"]\n",
            "working_hours.days",
        ),
        ("[advisor]\nreview = \"mondays\"\n", "advisor.review"),
        ("[budget]\ndaily_usd = 1.005\n", "budget.daily_usd"),
        (
            "[notifications]\nenabled = \"yes\"\n",
            "notifications.enabled",
        ),
        ("[endpoints]\ngmail = \"\"\n", "endpoints.gmail"),
        ("[advisor\n", "settings.toml"),
    ] {
        let err = settings::parse(text).expect_err(text);
        assert!(err.contains(named), "{text:?} -> {err}");
    }
}

#[test]
fn set_writes_one_key_and_keeps_every_other_line() {
    let root = scratch("set");
    fs::create_dir_all(&root).unwrap();
    let path = root.join(folder::SETTINGS_FILE);
    let before = "# my notes\n[advisor]\ndaily_limit = 3 # three is plenty\n\n[endpoints]\nwork = \"local\"\n";
    fs::write(&path, before).unwrap();

    settings::set(&root, "advisor.daily_limit", "5").unwrap();
    settings::set(&root, "notifications.enabled", "on").unwrap();
    settings::set(&root, "advisor.batch_times", "08:30, 12:00").unwrap();
    settings::set(&root, "budget.daily_usd", "2.5").unwrap();
    settings::set(&root, "endpoints.gmail", "hosted").unwrap();
    settings::set(&root, "advisor.review", "wed 10:00").unwrap();

    let after = fs::read_to_string(&path).unwrap();
    assert!(
        after.starts_with("# my notes\n[advisor]\ndaily_limit = 5 # three is plenty\n"),
        "{after}"
    );
    let s = settings::read(&root).unwrap();
    assert_eq!(s.advisor.daily_limit, 5);
    assert!(s.notifications.enabled);
    assert_eq!(
        s.advisor.batch_times,
        vec![ClockTime::hm(8, 30), ClockTime::hm(12, 0)]
    );
    assert_eq!(s.budget.daily_usd, Usd::cents(250));
    assert_eq!(s.endpoints["gmail"], "hosted");
    assert_eq!(s.endpoints["work"], "local");
    assert_eq!(
        s.advisor.review,
        Review::At {
            day: Weekday::Wed,
            time: ClockTime::hm(10, 0)
        }
    );
    settings::set(&root, "advisor.review", "off").unwrap();
    assert_eq!(settings::read(&root).unwrap().advisor.review, Review::Off);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "settings.toml is readable only by you");
    }
}

#[test]
fn set_with_an_unknown_key_changes_nothing() {
    let root = scratch("set-unknown");
    fs::create_dir_all(&root).unwrap();
    let path = root.join(folder::SETTINGS_FILE);

    // With no file, none is made.
    let err = settings::set(&root, "advisor.daily_limt", "5").unwrap_err();
    assert!(matches!(err, SetError::UnknownKey(_)), "{err:?}");
    assert!(err.to_string().contains("advisor.daily_limt"), "{err}");
    assert!(!path.exists());

    // With a file, its bytes stay as they were.
    fs::write(&path, settings::DEFAULT_FILE).unwrap();
    for (key, value) in [
        ("advisor.daily_limt", "5"),
        ("nonsense", "1"),
        ("advisor", "5"),
        ("endpoints", "local"),
        ("endpoints.gmail.extra", "local"),
        ("handoff.unknown", "on"),
    ] {
        let err = settings::set(&root, key, value).unwrap_err();
        assert!(matches!(err, SetError::UnknownKey(_)), "{key}: {err:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            settings::DEFAULT_FILE,
            "{key}"
        );
    }

    // A known key with a value it cannot take changes nothing either.
    for (key, value) in [
        ("advisor.daily_limit", "many"),
        ("working_hours.start", "25:00"),
        ("notifications.enabled", "maybe"),
        ("budget.per_job_usd", "-1"),
    ] {
        let err = settings::set(&root, key, value).unwrap_err();
        assert!(matches!(err, SetError::BadValue { .. }), "{key}: {err:?}");
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            settings::DEFAULT_FILE,
            "{key}"
        );
    }
}

#[test]
fn the_server_reads_settings_at_start_and_again_when_the_file_changes() {
    let root = folder("settings-live");
    fs::write(
        root.join(folder::SETTINGS_FILE),
        "[advisor]\ndaily_limit = 7\n",
    )
    .unwrap();
    let routes = vec![server::core_routes(), server::screens::routes::<Unwired>()];
    let running = start(options(&root, &clock()).routes(routes));
    let file = running.info().clone();
    assert_eq!(
        status(&file)["settings"]["values"]["advisor"]["daily_limit"],
        7
    );

    settings::set(&root, "advisor.daily_limit", "2").unwrap();
    eventually("the server reads the change", || {
        status(&file)["settings"]["values"]["advisor"]["daily_limit"] == 2
    });

    // The page changes one too, by the same rules.
    let set = |key: &str, value: &str| {
        send_json(
            &file,
            "POST",
            "/settings",
            &json!({"key": key, "value": value}),
        )
    };
    let (code, refused) = set("advisor.daily_limit", "many");
    assert_eq!(code, 400, "{refused}");
    assert!(
        refused["error"].to_string().contains("daily_limit"),
        "{refused}"
    );
    assert_eq!(set("advisor.daily_limt", "5").0, 400);
    assert_eq!(set("advisor.daily_limit", "4").0, 200);
    eventually("the server reads what the page changed", || {
        status(&file)["settings"]["values"]["advisor"]["daily_limit"] == 4
    });
    settings::set(&root, "advisor.daily_limit", "2").unwrap();
    eventually("the server reads the change", || {
        status(&file)["settings"]["values"]["advisor"]["daily_limit"] == 2
    });

    // A broken edit is reported, and the last good settings stay in use. It is saved in
    // place, as many editors do: the file is emptied, and its text comes a few ticks later.
    let mut saving = fs::File::create(root.join(folder::SETTINGS_FILE)).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(50));
    saving
        .write_all(b"[advisor]\ndaily_limit = \"x\"\n")
        .unwrap();
    drop(saving);
    eventually("the server reports the broken file", || {
        status(&file)["settings"]["error"].is_string()
    });
    assert_eq!(
        status(&file)["settings"]["values"]["advisor"]["daily_limit"],
        2
    );
    running.stop();
}
