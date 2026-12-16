//! The loader: reads a pack folder or a kind file into schema types and validates it.
//! A pack that fails any check here does not load. These are the tier 1 checks, and the
//! static half of each kernel extension point's check (§03, "Extension points").

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use super::records::is_record_type;
use super::{
    BehaviourDef, ChoiceTemplate, Grounding, KindDef, Manifest, Pack, Schema, Target, ValueType,
};
use crate::KERNEL_VERSION;
use crate::nouns::{Change, KindId, namespace_of};
use crate::questions::{AnswerShape, Predicate, QuestionTemplate, time_unit};

/// Why a pack or kind file did not load: every problem found, not only the first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadError {
    pub reasons: Vec<String>,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the pack does not load:\n  {}",
            self.reasons.join("\n  ")
        )
    }
}

impl std::error::Error for LoadError {}

/// Read one YAML file. Every pack and kind file goes through here, so the YAML reader can
/// be replaced in one place.
pub(crate) fn read_yaml<T: DeserializeOwned>(path: &Path) -> Result<T, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("cannot read it: {e}"))?;
    serde_saphyr::from_str(&text).map_err(|e| e.to_string())
}

fn yaml_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "yaml" || x == "yml"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

fn shown(dir: &Path, path: &Path) -> String {
    path.strip_prefix(dir).unwrap_or(path).display().to_string()
}

/// Load a pack folder: `pack.yaml`, `kinds/`, `behaviours/`, `questions/` and
/// `choices/`. Folders that belong to library extension points are left to them. `uses`
/// are packs already loaded that this one refers to.
pub fn load_pack(dir: &Path, uses: &[&Pack]) -> Result<Pack, LoadError> {
    let mut reasons = Vec::new();
    let manifest: Manifest = read_yaml(&dir.join("pack.yaml")).map_err(|e| LoadError {
        reasons: vec![format!("pack.yaml: {e}")],
    })?;

    fn each<T: DeserializeOwned>(
        dir: &Path,
        folder: &str,
        reasons: &mut Vec<String>,
    ) -> Vec<(String, T)> {
        yaml_files(&dir.join(folder))
            .into_iter()
            .filter_map(|path| match read_yaml(&path) {
                Ok(item) => Some((shown(dir, &path), item)),
                Err(e) => {
                    reasons.push(format!("{}: {e}", shown(dir, &path)));
                    None
                }
            })
            .collect()
    }
    let kinds: Vec<(String, KindDef)> = each(dir, "kinds", &mut reasons);
    let behaviours: Vec<(String, BehaviourDef)> = each(dir, "behaviours", &mut reasons);
    let questions: Vec<(String, QuestionTemplate)> = each(dir, "questions", &mut reasons);
    let choices: Vec<(String, ChoiceTemplate)> = each(dir, "choices", &mut reasons);

    let mut schema = Schema::default();
    for (file, kind) in kinds {
        add_kind(&mut schema, kind, &file, &mut reasons);
    }
    for (file, b) in behaviours {
        if schema.behaviours.insert(b.behaviour.clone(), b).is_some() {
            reasons.push(format!("{file}: the behaviour is defined twice"));
        }
    }
    for (file, q) in questions {
        if schema.questions.insert(q.question.clone(), q).is_some() {
            reasons.push(format!("{file}: the question is defined twice"));
        }
    }
    for (file, c) in choices {
        if schema.choices.insert(c.choice.clone(), c).is_some() {
            reasons.push(format!("{file}: the choice is defined twice"));
        }
    }
    finish(manifest, dir, schema, uses, reasons)
}

/// Load a loose kind file. It belongs to the implicit pack `yours`, which needs no
/// manifest, so its names are `yours/...`.
pub fn load_kind_file(path: &Path) -> Result<Pack, LoadError> {
    let kind: KindDef = read_yaml(path).map_err(|e| LoadError {
        reasons: vec![format!("{}: {e}", path.display())],
    })?;
    let manifest = Manifest {
        pack: "yours".into(),
        version: "0.0.0".into(),
        kernel: format!("={KERNEL_VERSION}"),
        purpose: String::new(),
        not_modelled: Vec::new(),
        uses: Vec::new(),
        adds: None,
        permissions: BTreeMap::new(),
        code: None,
        settles_per_month: None,
    };
    let mut reasons = Vec::new();
    let mut schema = Schema::default();
    let file = path.display().to_string();
    add_kind(&mut schema, kind, &file, &mut reasons);
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    finish(manifest, &dir, schema, &[], reasons)
}

fn add_kind(schema: &mut Schema, kind: KindDef, file: &str, reasons: &mut Vec<String>) {
    for (name, def) in &kind.events {
        if schema
            .event_types
            .insert(name.clone(), def.clone())
            .is_some()
        {
            reasons.push(format!("{file}: event type {name} is defined twice"));
        }
    }
    for (name, def) in &kind.relations {
        let mut def = def.clone();
        def.from = kind.kind.clone();
        if schema.relation_types.insert(name.clone(), def).is_some() {
            reasons.push(format!("{file}: relation type {name} is defined twice"));
        }
    }
    if schema
        .kinds
        .insert(kind.kind.clone(), kind.clone())
        .is_some()
    {
        reasons.push(format!("{file}: kind {} is defined twice", kind.kind));
    }
}

fn finish(
    manifest: Manifest,
    dir: &Path,
    schema: Schema,
    uses: &[&Pack],
    mut reasons: Vec<String>,
) -> Result<Pack, LoadError> {
    let mut full = Schema::base();
    for pack in uses {
        reasons.extend(add_used(&mut full, &pack.full));
    }
    reasons.extend(full.merge(&schema));
    reasons.extend(validate(&manifest, &schema, &full));
    if reasons.is_empty() {
        Ok(Pack {
            manifest,
            dir: dir.to_path_buf(),
            schema,
            full,
        })
    } else {
        Err(LoadError { reasons })
    }
}

/// Add a used pack's full schema. Two used packs that share a pack each hold a copy of
/// it, so a name already there with the same definition is that pack met again, not a
/// second definition. A different definition of the name is still a problem.
fn add_used(full: &mut Schema, used: &Schema) -> Vec<String> {
    fn unseen<K: Ord + Clone, V: Clone + PartialEq>(
        have: &BTreeMap<K, V>,
        from: &BTreeMap<K, V>,
    ) -> BTreeMap<K, V> {
        from.iter()
            .filter(|(k, v)| have.get(*k) != Some(*v))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }
    let fresh = Schema {
        kinds: unseen(&full.kinds, &used.kinds),
        event_types: unseen(&full.event_types, &used.event_types),
        relation_types: unseen(&full.relation_types, &used.relation_types),
        behaviours: unseen(&full.behaviours, &used.behaviours),
        questions: unseen(&full.questions, &used.questions),
        choices: unseen(&full.choices, &used.choices),
    };
    full.merge(&fresh)
}

// ---------------------------------------------------------------------------
// Validation

/// Whether a kernel version is inside a range such as `>=0.1 <0.2`.
pub(crate) fn supports(range: &str, version: &str) -> bool {
    fn parse(v: &str) -> Option<(u64, u64, u64)> {
        let mut parts = v.split('.').map(|p| p.parse::<u64>());
        let major = parts.next()?.ok()?;
        let minor = parts.next().unwrap_or(Ok(0)).ok()?;
        let patch = parts.next().unwrap_or(Ok(0)).ok()?;
        Some((major, minor, patch))
    }
    let Some(have) = parse(version) else {
        return false;
    };
    let mut any = false;
    for part in range.split([' ', ',']).filter(|p| !p.is_empty()) {
        any = true;
        let (op, v) = ["<=", ">=", "<", ">", "="]
            .iter()
            .find_map(|op| part.strip_prefix(op).map(|v| (*op, v)))
            .unwrap_or(("=", part));
        let Some(want) = parse(v) else { return false };
        let ok = match op {
            "<=" => have <= want,
            ">=" => have >= want,
            "<" => have < want,
            ">" => have > want,
            _ => have == want,
        };
        if !ok {
            return false;
        }
    }
    any
}

fn versioned(id: &str) -> bool {
    id.rsplit_once("-v")
        .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn validate(manifest: &Manifest, own: &Schema, full: &Schema) -> Vec<String> {
    let mut r = Vec::new();
    let pack = manifest.pack.as_str();

    // The manifest.
    if pack.is_empty()
        || !pack
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        r.push(format!(
            "pack.yaml: `{pack}` is not a pack name (lower case, digits and _)"
        ));
    }
    if !supports(&manifest.kernel, KERNEL_VERSION) {
        r.push(format!(
            "pack.yaml: kernel {KERNEL_VERSION} is outside `{}`",
            manifest.kernel
        ));
    }
    if let Some(adds) = &manifest.adds {
        let check = |what: &str, listed: &[String], held: BTreeSet<String>, r: &mut Vec<String>| {
            let listed: BTreeSet<String> = listed.iter().cloned().collect();
            if listed != held {
                r.push(format!(
                    "pack.yaml: adds.{what} lists {listed:?}, and the folder holds {held:?}"
                ));
            }
        };
        check(
            "kinds",
            &adds.kinds,
            own.kinds.keys().map(|k| k.to_string()).collect(),
            &mut r,
        );
        check(
            "behaviours",
            &adds.behaviours,
            own.behaviours.keys().map(|k| k.to_string()).collect(),
            &mut r,
        );
        check(
            "questions",
            &adds.questions,
            own.questions.keys().map(|k| k.to_string()).collect(),
            &mut r,
        );
        check(
            "choices",
            &adds.choices,
            own.choices.keys().map(|k| k.to_string()).collect(),
            &mut r,
        );
    }

    // A record type is the kernel's: a pack names it and does not declare it.
    for id in own.event_types.keys().filter(|id| is_record_type(id)) {
        r.push(format!(
            "event type {id} is a record type the kernel declares; name it without declaring it"
        ));
    }

    // Names: pack/name, in this pack, and versions in the name where they score.
    let mut name = |what: &str, id: &str, needs_version: bool| match namespace_of(id) {
        Some(p) if p == pack => {
            if needs_version && !versioned(id) {
                r.push(format!("{what} {id} has no version suffix such as -v1"));
            }
        }
        Some(p) => r.push(format!("{what} {id} is named for pack `{p}`, not `{pack}`")),
        None => r.push(format!("{what} `{id}` is not named pack/name")),
    };
    for id in own.kinds.keys() {
        name("kind", id.as_str(), false);
    }
    for id in own.event_types.keys().filter(|id| !is_record_type(id)) {
        name("event type", id.as_str(), false);
    }
    for id in own.relation_types.keys() {
        name("relation type", id.as_str(), false);
    }
    for id in own.behaviours.keys() {
        name("behaviour", id.as_str(), true);
    }
    for id in own.questions.keys() {
        name("question", id.as_str(), true);
    }
    for id in own.choices.keys() {
        name("choice", id.as_str(), false);
    }

    // Who reads each attribute: (kind, attribute) pairs named in some behaviour's reads.
    let mut read: BTreeSet<(KindId, String)> = BTreeSet::new();
    for b in full.behaviours.values() {
        for path in &b.reads {
            match path.rsplit_once('.') {
                Some((kind, attr)) => read.insert((KindId::new(kind), attr.to_owned())),
                None => read.insert((b.kind.clone(), path.clone())),
            };
        }
    }

    for kind in own.kinds.values() {
        let k = &kind.kind;
        if kind.version == 0 {
            r.push(format!("kind {k}: version starts at 1"));
        }
        for (attr, def) in &kind.attributes {
            let at = format!("kind {k}: attribute `{attr}`");
            if def.value_type == ValueType::Number && def.unit.as_deref().is_none_or(str::is_empty)
            {
                r.push(format!("{at} is a number with no unit"));
            }
            if def.value_type == ValueType::Enum && def.values.is_empty() {
                r.push(format!("{at} is an enum with no values"));
            }
            match &def.observer {
                None => {}
                Some(Predicate::Latest { event, field }) => match full.event_types.get(event) {
                    None => r.push(format!(
                        "{at}: its observer reads {event}, which is not declared"
                    )),
                    Some(et) => match et.fields.get(field) {
                        None => r.push(format!("{at}: {event} has no field `{field}`")),
                        Some(f) if f.value_type != def.value_type => r.push(format!(
                            "{at}: field `{field}` of {event} is not the attribute's type"
                        )),
                        Some(_) => {}
                    },
                },
                Some(Predicate::Count { event }) => {
                    if !full.event_types.contains_key(event) {
                        r.push(format!(
                            "{at}: its observer reads {event}, which is not declared"
                        ));
                    }
                    if def.value_type != ValueType::Number {
                        r.push(format!("{at}: a count is a number"));
                    }
                }
                Some(_) => r.push(format!("{at}: an attribute is read by `latest` or `count`")),
            }
            if def.observer.is_none() && !read.contains(&(k.clone(), attr.clone())) {
                r.push(format!("{at} has no observer and nothing reads it"));
            }
        }
        for (event, def) in &kind.events {
            if def.version == 0 {
                r.push(format!("event type {event}: version starts at 1"));
            }
            for (field, f) in &def.fields {
                if f.value_type == ValueType::Number && f.unit.as_deref().is_none_or(str::is_empty)
                {
                    r.push(format!(
                        "event type {event}: field `{field}` is a number with no unit"
                    ));
                }
            }
        }
        for (rel, def) in &kind.relations {
            if def.version == 0 {
                r.push(format!("relation type {rel}: version starts at 1"));
            }
            match full.kinds.get(&def.to) {
                None => r.push(format!(
                    "relation type {rel}: kind {} is not declared",
                    def.to
                )),
                Some(to) => {
                    for attr in &def.reads {
                        if !to.attributes.contains_key(attr) {
                            r.push(format!(
                                "relation type {rel}: {} has no attribute `{attr}`",
                                def.to
                            ));
                        }
                    }
                }
            }
            for event in &def.carries {
                if !full.event_types.contains_key(event) {
                    r.push(format!(
                        "relation type {rel}: it carries {event}, which is not declared"
                    ));
                }
            }
        }
    }

    for b in own.behaviours.values() {
        validate_behaviour(b, full, &mut r);
    }
    // Several behaviours may be scored for one thing; exactly one is active.
    let mut active: BTreeMap<(&KindId, &Target), usize> = BTreeMap::new();
    for b in full.behaviours.values() {
        *active.entry((&b.kind, &b.governs)).or_default() += usize::from(b.active);
    }
    for ((kind, target), n) in active {
        if n != 1
            && own
                .behaviours
                .values()
                .any(|b| b.kind == *kind && b.governs == *target)
        {
            r.push(format!(
                "{kind} has {n} active behaviours for {target:?}; exactly one is active"
            ));
        }
    }

    for q in own.questions.values() {
        validate_question(q, full, &mut r);
    }

    for c in own.choices.values() {
        validate_choice(c, full, &mut r);
    }
    // "Do nothing" always exists, for every kind that has choices.
    let mut kinds_with_choices: BTreeMap<&KindId, bool> = BTreeMap::new();
    for c in full.choices.values() {
        *kinds_with_choices.entry(&c.for_kind).or_default() |= c.change == Change::Nothing;
    }
    for (kind, has_nothing) in kinds_with_choices {
        if !has_nothing && own.choices.values().any(|c| c.for_kind == *kind) {
            r.push(format!(
                "kind {kind} has choices and no do nothing choice (`change: nothing`)"
            ));
        }
    }
    r
}

fn validate_behaviour(b: &BehaviourDef, full: &Schema, r: &mut Vec<String>) {
    let at = format!("behaviour {}", b.behaviour);
    let Some(kind) = full.kinds.get(&b.kind) else {
        r.push(format!("{at}: kind {} is not declared", b.kind));
        return;
    };
    if b.grounding == Grounding::Observed {
        r.push(format!(
            "{at}: a behaviour is grounded as rule, fitted, voice or assumed, never observed"
        ));
    }
    if b.form.is_empty() || b.form_version.is_empty() {
        r.push(format!("{at}: it names no form and form version"));
    }
    match &b.governs {
        Target::Event(event) => {
            if !full.event_types.contains_key(event) {
                r.push(format!("{at}: it governs {event}, which is not declared"));
            } else if !b.emits.contains(event) {
                r.push(format!("{at}: it governs {event} and does not emit it"));
            }
        }
        Target::Variable(var) => {
            if !kind.attributes.contains_key(var) {
                r.push(format!(
                    "{at}: it governs `{var}`, which {} does not have",
                    b.kind
                ));
            }
        }
    }
    for event in b.on.iter().chain(&b.emits) {
        if !full.event_types.contains_key(event) {
            r.push(format!("{at}: event type {event} is not declared"));
        }
    }
    for path in &b.reads {
        match path.rsplit_once('.') {
            None if !kind.attributes.contains_key(path) => {
                r.push(format!(
                    "{at}: it reads `{path}`, which {} does not have",
                    b.kind
                ));
            }
            None => {}
            Some((other, attr)) => {
                let other = KindId::new(other);
                let reachable = full.relation_types.values().any(|rel| {
                    rel.from == b.kind && rel.to == other && rel.reads.iter().any(|a| a == attr)
                });
                if !full
                    .kinds
                    .get(&other)
                    .is_some_and(|k| k.attributes.contains_key(attr))
                {
                    r.push(format!("{at}: it reads `{path}`, which does not exist"));
                } else if !reachable {
                    r.push(format!(
                        "{at}: it reads `{path}`, and no relation from {} lets it",
                        b.kind
                    ));
                }
            }
        }
    }
    for input in &b.settable {
        if !b.params.contains_key(input.as_str()) {
            r.push(format!(
                "{at}: settable input `{input}` is not one of its parameters"
            ));
        }
    }
    if b.params.values().any(|v| !v.is_finite()) {
        r.push(format!("{at}: a parameter is not a finite number"));
    }
    match (b.grounding, &b.assumed) {
        (Grounding::Assumed, None) => r.push(format!(
            "{at}: an assumed behaviour states a range, a best guess and how sure you are"
        )),
        (_, Some(a)) => {
            if !b.params.contains_key(&a.param) {
                r.push(format!(
                    "{at}: its assumed range is for `{}`, which is not a parameter",
                    a.param
                ));
            }
            if !(a.low <= a.best && a.best <= a.high) || !(0.0..=1.0).contains(&a.sure) {
                r.push(format!(
                    "{at}: its assumed range needs low <= best <= high and sure between 0 and 1"
                ));
            }
        }
        _ => {}
    }
    if b.grounding == Grounding::Fitted && b.backtest.as_deref().is_none_or(str::is_empty) {
        r.push(format!(
            "{at}: a fitted behaviour names the backtest it passed"
        ));
    }
}

fn validate_question(q: &QuestionTemplate, full: &Schema, r: &mut Vec<String>) {
    let at = format!("question {}", q.question);
    if !full.kinds.contains_key(&q.about) {
        r.push(format!("{at}: kind {} is not declared", q.about));
    }
    match &q.answer {
        AnswerShape::Outcomes(names) => {
            let distinct: BTreeSet<&String> = names.iter().collect();
            if names.len() < 2
                || distinct.len() != names.len()
                || names.iter().any(String::is_empty)
            {
                r.push(format!(
                    "{at}: named outcomes are two or more distinct names"
                ));
            }
        }
        AnswerShape::Number { unit } if unit.is_empty() => {
            r.push(format!("{at}: a number has a unit"));
        }
        AnswerShape::Number { .. } => {
            if let Some(unit) = q.answer.decimal_unit()
                && !crate::decimal::valid_unit(unit)
            {
                r.push(format!("{at}: an exact unit takes the form decimal:XXX"));
            }
        }
    }
    if q.horizon.0 <= 0 {
        r.push(format!("{at}: its horizon is longer than zero"));
    }
    for v in &q.void_if {
        if !full.event_types.contains_key(&v.event) {
            r.push(format!(
                "{at}: it is void on {}, which is not declared",
                v.event
            ));
        }
    }
    let predicate = match (&q.settle, &q.observer) {
        (Some(p), None) => p,
        (None, Some(_)) => return,
        _ => {
            r.push(format!(
                "{at}: it settles on one predicate or one named observer"
            ));
            return;
        }
    };
    for event in predicate.reads() {
        if !full.event_types.contains_key(event) {
            r.push(format!(
                "{at}: it settles on {event}, which is not declared"
            ));
        }
    }
    if q.answer.decimal_unit().is_some() {
        let valid = match predicate {
            Predicate::Latest { event, field } => full.event_types.get(event).is_some_and(|e| {
                [field.as_str(), "currency"].iter().all(|name| {
                    e.fields
                        .get(*name)
                        .is_some_and(|f| f.value_type == ValueType::Text)
                })
            }),
            _ => false,
        };
        if !valid {
            r.push(format!(
                "{at}: a decimal requires latest with text fields for the amount and currency"
            ));
        }
        return;
    }
    let outcomes = |want: BTreeSet<String>| match &q.answer {
        AnswerShape::Outcomes(names) if names.iter().cloned().collect::<BTreeSet<_>>() == want => {
            None
        }
        _ => Some(format!("{at}: its answer is the named outcomes {want:?}")),
    };
    let number = |time: bool| match &q.answer {
        AnswerShape::Number { unit } if !time || time_unit(unit).is_some() => None,
        AnswerShape::Number { .. } => Some(format!(
            "{at}: time is measured in seconds, minutes, hours, days or weeks"
        )),
        AnswerShape::Outcomes(_) => Some(format!("{at}: its answer is a number")),
    };
    let problem = match predicate {
        Predicate::EventBy { .. } => outcomes(["yes".to_owned(), "no".to_owned()].into()),
        Predicate::FirstOf { events, otherwise } => {
            let mut want: BTreeSet<String> = events.keys().cloned().collect();
            want.insert(otherwise.clone());
            if events.is_empty() {
                Some(format!("{at}: first_of names its events"))
            } else {
                outcomes(want)
            }
        }
        Predicate::Count { .. } => number(false),
        Predicate::TimeTo { .. } => number(true),
        Predicate::Latest { event, field } => match full
            .event_types
            .get(event)
            .and_then(|e| e.fields.get(field))
        {
            Some(f) if f.value_type == ValueType::Number => number(false),
            _ => Some(format!("{at}: {event} has no number field `{field}`")),
        },
    };
    r.extend(problem);
}

fn validate_choice(c: &ChoiceTemplate, full: &Schema, r: &mut Vec<String>) {
    let at = format!("choice {}", c.choice);
    if !full.kinds.contains_key(&c.for_kind) {
        r.push(format!("{at}: kind {} is not declared", c.for_kind));
    }
    for q in &c.opens {
        if !full.questions.contains_key(q) {
            r.push(format!("{at}: it opens {q}, which is not declared"));
        }
    }
    match &c.change {
        Change::Nothing => {}
        Change::Inject(events) => {
            if events.is_empty() {
                r.push(format!(
                    "{at}: it injects nothing; write `change: nothing` instead"
                ));
            }
            for inject in events {
                match full.event_types.get(&inject.event) {
                    None => r.push(format!(
                        "{at}: it injects {}, which is not declared",
                        inject.event
                    )),
                    Some(et) => {
                        for field in inject.fields.keys() {
                            if !et.fields.contains_key(field) {
                                r.push(format!("{at}: {} has no field `{field}`", inject.event));
                            }
                        }
                    }
                }
            }
        }
        Change::Set(settings) => {
            if settings.is_empty() {
                r.push(format!(
                    "{at}: it sets nothing; write `change: nothing` instead"
                ));
            }
            for s in settings {
                match full.behaviours.get(&s.behaviour) {
                    None => r.push(format!(
                        "{at}: it sets an input of {}, which is not declared",
                        s.behaviour
                    )),
                    Some(b) if b.kind != c.for_kind => r.push(format!(
                        "{at}: {} belongs to {}, not {}",
                        s.behaviour, b.kind, c.for_kind
                    )),
                    Some(b) if !b.settable.contains(&s.input) => r.push(format!(
                        "{at}: it sets `{}`, which {} does not declare settable",
                        s.input, s.behaviour
                    )),
                    Some(_) => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::supports;

    #[test]
    fn kernel_ranges() {
        assert!(supports(">=0.1 <0.2", "0.1.0"));
        assert!(supports(">=0.1, <0.2", "0.1.9"));
        assert!(!supports(">=0.1 <0.2", "0.2.0"));
        assert!(!supports(">=1.0 <2.0", "0.1.0"));
        assert!(supports("=0.1.0", "0.1.0"));
        assert!(!supports("", "0.1.0"));
    }
}
