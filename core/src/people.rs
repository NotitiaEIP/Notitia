// Who is who in the meetings, the same in every app: a person is told by the first name as it was written and never by
// the voice (product rule 4), so "clément", "Clément" and "Clement" are one person, whatever speaker said it. Each
// takes a colour in the order their name first appears. docs/adr/0024-personnes.md.

use std::collections::{BTreeMap, HashMap};
use std::mem;

use serde::Serialize;
use time::UtcDateTime;

use crate::meeting::{ActionId, Meeting, MeetingId, MinutesState};
use crate::retold::Retold;

/// As many as the palette of each theme holds (DESIGN.md, « Les locuteurs »): the first nine people have nine colours.
pub const PERSON_COLOURS: u8 = 9;

// The letters of the languages of the users that carry a mark. The same table as the Kotlin it replaced: a name keeps
// the key it had, so no one changes colour. A full Unicode decomposition would take a crate and move every key.
fn plain(letter: char) -> Option<&'static str> {
    Some(match letter {
        'à' | 'â' | 'ä' | 'á' => "a",
        'ç' => "c",
        'é' | 'è' | 'ê' | 'ë' => "e",
        'î' | 'ï' | 'í' => "i",
        'ô' | 'ö' | 'ó' => "o",
        'ù' | 'û' | 'ü' | 'ú' => "u",
        'ÿ' => "y",
        'ñ' => "n",
        'œ' => "oe",
        'æ' => "ae",
        _ => return None,
    })
}

// Words are told apart by one space of any kind, then lower-cased, then stripped of their marks, in that order: an
// upper-case letter with a mark is first made lower-case, then plain.
pub fn key(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let mut key = String::with_capacity(name.len());
    for letter in words.join(" ").to_lowercase().chars() {
        match plain(letter) {
            Some(plain) => key.push_str(plain),
            None => key.push(letter),
        }
    }
    key
}

// The names a meeting holds, in order: its speakers as they spoke, then the owners its minutes name, those of `besides`
// left out. A blank one names nobody.
fn names<'a>(meeting: &'a Meeting, besides: Option<&'a ActionId>) -> impl Iterator<Item = &'a str> {
    let actions = match &meeting.minutes {
        MinutesState::Written { minutes } => minutes.actions.as_slice(),
        MinutesState::Writing | MinutesState::Failed | MinutesState::Unavailable => &[],
    };
    let owners =
        actions.iter().filter(move |action| Some(&action.id) != besides).filter_map(|action| action.owner.as_deref());
    meeting.speakers.iter().map(String::as_str).chain(owners).filter(|name| !name.trim().is_empty())
}

// A first name typed as the owner of `action` takes the spelling its meeting already has for that person, among the
// speakers first, then the owners of its other actions: "clement" becomes "Clément", with Clément's colour, in every
// app. The action's own owner is not asked, so that a name written badly can be written again.
pub(crate) fn spelling(typed: String, meeting: &Meeting, action: &ActionId) -> String {
    let typed_key = key(&typed);
    names(meeting, Some(action)).find(|name| key(name) == typed_key).map_or(typed, str::to_owned)
}

/// Who is who, as every app colours people: told by the library before the meetings that bring a name, and made again
/// from the meetings at each launch, never stored.
///
/// Product rule 1: outside the tests it has no `Debug`, so no log can print a name.
#[derive(Clone, Default, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct People {
    // Each spelling the meetings hold, with the colour of its person: for the views that mix the meetings.
    colours: BTreeMap<String, u8>,
    // The people of each meeting that names someone, in the order of its names, each with a colour that no other of
    // the meeting has, while there are colours left: its faces, its minutes, and the names offered for its actions.
    meetings: BTreeMap<MeetingId, Vec<Named>>,
}

#[derive(Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(Debug))]
pub struct Named {
    name: String,
    colour: u8,
    // How else the meeting writes this person, as a speaker or an owner: "Clement" in minutes the model wrote, beside
    // "Clément" who spoke. So that an app finds the colour of any name of the meeting without a key of its own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    other_spellings: Vec<String>,
}

impl People {
    /// The table of `meetings`, whatever their order.
    pub fn of<'a>(meetings: impl IntoIterator<Item = &'a Meeting>) -> Self {
        made(&meetings.into_iter().map(Said::of).collect()).0
    }
}

/// What the apps are told of who is who: the whole table the first time, then only what changed since they last heard
/// it, the people of the meetings whose list moved, the meetings that left the table, and the colour of every spelling
/// only when one moved. So that a change, or a meeting received, is told in the size of what it changed.
///
/// Product rule 1: outside the tests it has no `Debug`, so no log can print a name.
#[derive(Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(Debug))]
pub struct PeopleChange {
    // The table told is all of it: what the app held is replaced.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    whole: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    colours: Option<BTreeMap<String, u8>>,
    meetings: BTreeMap<MeetingId, Vec<Named>>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    gone: Vec<MeetingId>,
}

impl PeopleChange {
    fn between(before: Option<&People>, made: &People) -> Self {
        let Some(before) = before else {
            return Self {
                whole: true,
                colours: Some(made.colours.clone()),
                meetings: made.meetings.clone(),
                gone: Vec::new(),
            };
        };
        let meetings = made
            .meetings
            .iter()
            .filter(|(id, named)| before.meetings.get(*id) != Some(*named))
            .map(|(id, named)| (id.clone(), named.clone()));
        Self {
            whole: false,
            colours: (before.colours != made.colours).then(|| made.colours.clone()),
            meetings: meetings.collect(),
            gone: before.meetings.keys().filter(|id| !made.meetings.contains_key(*id)).cloned().collect(),
        }
    }
}

// What the table is made from, for one meeting: kept, so that a change that leaves it as it was makes nothing again,
// and with the key of each name, so that a table made again keys only the meeting that changed.
#[derive(PartialEq)]
struct Said {
    started_at: UtcDateTime,
    names: Vec<(String, String)>,
}

impl Said {
    fn of(meeting: &Meeting) -> (MeetingId, Self) {
        let names = names(meeting, None).map(|name| (key(name), name.to_owned())).collect();
        (meeting.id.clone(), Self { started_at: meeting.started_at, names })
    }
}

// The table, and the colour of each person by their key.
fn made(said: &BTreeMap<MeetingId, Said>) -> (People, HashMap<String, u8>) {
    // The oldest first. The identifier settles a tie, so that the colours do not depend on the order of the list.
    let mut oldest: Vec<(&MeetingId, &Said)> = said.iter().collect();
    oldest.sort_by_key(|(id, said)| (said.started_at, *id));
    let mut ranks: HashMap<String, u8> = HashMap::new();
    let mut colours = BTreeMap::new();
    for (key, name) in oldest.iter().flat_map(|(_, said)| &said.names) {
        let next = next_colour(&ranks);
        let colour = *ranks.entry(key.clone()).or_insert(next);
        colours.entry(name.clone()).or_insert(colour);
    }
    let meetings = said
        .iter()
        .map(|(id, said)| (id.clone(), in_meeting(&said.names, &ranks)))
        .filter(|(_, named)| !named.is_empty())
        .collect();
    (People { colours, meetings }, ranks)
}

// The colour of the next person met: past nine, they come round again.
fn next_colour(ranks: &HashMap<String, u8>) -> u8 {
    (ranks.len() % usize::from(PERSON_COLOURS)) as u8
}

// Each person once, in the order of the names and in the spelling the meeting first wrote. Each keeps the colour of
// their person unless someone before took it, then takes the next one free, in this meeting only. Past nine people,
// the colours come round again.
fn in_meeting(names: &[(String, String)], ranks: &HashMap<String, u8>) -> Vec<Named> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let mut taken = [false; PERSON_COLOURS as usize];
    let mut named: Vec<Named> = Vec::new();
    for (key, name) in names {
        let Some(&own) = ranks.get(key.as_str()) else { continue };
        if let Some(&at) = seen.get(key.as_str()) {
            let person = &mut named[at];
            if person.name != *name && !person.other_spellings.contains(name) {
                person.other_spellings.push(name.clone());
            }
            continue;
        }
        let mut colour = own;
        while taken[usize::from(colour)] && !taken.iter().all(|taken| *taken) {
            colour = (colour + 1) % PERSON_COLOURS;
        }
        taken[usize::from(colour)] = true;
        seen.insert(key, named.len());
        named.push(Named { name: name.clone(), colour, other_spellings: Vec::new() });
    }
    named
}

/// The table as the apps last heard it, and what it was made from: the library tells what each change of the meetings
/// changes of it. While meetings are gathered, by a synchronisation or a file read, the table is made once, at the end:
/// made after each meeting received, it would cost the square of their number (docs/adr/0024-personnes.md). Each
/// meeting received meanwhile is told with its people, in the colours known and the next ones for a person met first, so
/// that no name ever shows without its colour; the end tells what the table, made whole, changes of that.
#[derive(Default)]
pub struct Roster {
    said: BTreeMap<MeetingId, Said>,
    told: Retold<People>,
    // The colour of each person as the table last made gave it, and of those met since while gathering.
    ranks: HashMap<String, u8>,
    // The gatherings open, and whether a meeting changed since the first opened.
    gathering: usize,
    gathered: bool,
}

impl Roster {
    /// Every meeting, as the list tells them: at launch, and when the samples are lent.
    pub fn listed(&mut self, meetings: &[Meeting]) -> Option<PeopleChange> {
        self.said = meetings.iter().map(Said::of).collect();
        self.tell()
    }

    /// A change that leaves the names and the start of a meeting as they were makes nothing again: a window heard, a
    /// tick, a title.
    pub fn changed(&mut self, meeting: &Meeting) -> Option<PeopleChange> {
        let (id, said) = Said::of(meeting);
        if self.said.get(&id) == Some(&said) {
            return None;
        }
        let change = if self.gathering > 0 {
            self.gathered = true;
            self.meanwhile(&id, &said)
        } else {
            None
        };
        self.said.insert(id, said);
        if self.gathering > 0 { change } else { self.tell() }
    }

    pub fn removed(&mut self, meetings: &[MeetingId]) -> Option<PeopleChange> {
        let before = self.said.len();
        self.said.retain(|id, _| !meetings.contains(id));
        if self.said.len() == before {
            return None;
        }
        if self.gathering == 0 {
            return self.tell();
        }
        self.gathered = true;
        let gone = self.told.amend(|heard| {
            meetings.iter().filter(|id| heard.meetings.remove(*id).is_some()).cloned().collect::<Vec<_>>()
        })?;
        (!gone.is_empty()).then(|| PeopleChange { whole: false, colours: None, meetings: BTreeMap::new(), gone })
    }

    /// Meetings are about to be received together.
    pub fn gather(&mut self) {
        self.gathering += 1;
    }

    /// The meetings gathered are all received: what the table, made once, changes of what the apps heard meanwhile.
    pub fn gathered(&mut self) -> Option<PeopleChange> {
        self.gathering = self.gathering.saturating_sub(1);
        if self.gathering > 0 || !mem::take(&mut self.gathered) {
            return None;
        }
        self.tell()
    }

    // The people of a meeting received while gathering, in the size of the meeting: the colours known, the next one for
    // each person met first, and the colour of each spelling the apps have not heard.
    fn meanwhile(&mut self, id: &MeetingId, said: &Said) -> Option<PeopleChange> {
        for (key, _) in &said.names {
            if !self.ranks.contains_key(key) {
                let next = next_colour(&self.ranks);
                self.ranks.insert(key.clone(), next);
            }
        }
        let named = in_meeting(&said.names, &self.ranks);
        let ranks = &self.ranks;
        self.told
            .amend(|heard| {
                let mut colours = false;
                for (key, name) in &said.names {
                    if !heard.colours.contains_key(name) {
                        heard.colours.insert(name.clone(), ranks[key]);
                        colours = true;
                    }
                }
                let mut change =
                    PeopleChange { whole: false, colours: None, meetings: BTreeMap::new(), gone: Vec::new() };
                if named.is_empty() {
                    if heard.meetings.remove(id).is_some() {
                        change.gone.push(id.clone());
                    }
                } else if heard.meetings.get(id) != Some(&named) {
                    heard.meetings.insert(id.clone(), named.clone());
                    change.meetings.insert(id.clone(), named);
                }
                if colours {
                    change.colours = Some(heard.colours.clone());
                }
                (colours || !change.meetings.is_empty() || !change.gone.is_empty()).then_some(change)
            })
            .flatten()
    }

    // What the table changes of the one the apps last heard, when it changes anything.
    fn tell(&mut self) -> Option<PeopleChange> {
        let (people, ranks) = made(&self.said);
        self.ranks = ranks;
        self.told.tell_change(people, PeopleChange::between)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use time::Duration;
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::testing::{meeting as made_up, written};
    use crate::testing::Draw;

    const FOR_THE_APPS: &str = include_str!("../tests/fixtures/bridge/people.json");

    // Started on the `day` of October 2026.
    fn meeting(id: &str, day: i64, speakers: &[&str], owners: &[&str]) -> Meeting {
        let mut meeting = made_up(id);
        meeting.started_at = utc_datetime!(2026-10-01 10:00) + Duration::days(day - 1);
        meeting.speakers = speakers.iter().map(|name| (*name).to_owned()).collect();
        meeting.minutes = written(&vec!["Relire"; owners.len()]);
        if let MinutesState::Written { minutes } = &mut meeting.minutes {
            for (action, owner) in minutes.actions.iter_mut().zip(owners) {
                action.owner = Some((*owner).to_owned());
            }
        }
        meeting
    }

    fn colour(people: &People, name: &str) -> Option<u8> {
        people.colours.get(name).copied()
    }

    fn of_meeting(people: &People, id: &str) -> Vec<(String, u8)> {
        let named = people.meetings.get(&MeetingId::new(id).unwrap()).cloned().unwrap_or_default();
        named.into_iter().map(|named| (named.name, named.colour)).collect()
    }

    fn spellings(people: &People, id: &str) -> Vec<Vec<String>> {
        let named = people.meetings.get(&MeetingId::new(id).unwrap()).cloned().unwrap_or_default();
        named.into_iter().map(|named| named.other_spellings).collect()
    }

    fn ten() -> Vec<String> {
        (0..=PERSON_COLOURS).map(|rank| format!("Personne {rank}")).collect()
    }

    fn refs(names: &[String]) -> Vec<&str> {
        names.iter().map(String::as_str).collect()
    }

    #[test]
    fn first_names_match_whatever_their_case_accents_or_spaces() {
        assert_eq!(key("  Clément "), "clement");
        assert_eq!(key("clement"), key("CLÉMENT"));
        assert_eq!(key("Anne   Marie"), "anne marie");
        assert_eq!(key("Zoé"), "zoe");
    }

    #[test]
    fn a_space_of_any_kind_is_a_space() {
        // A no-break space, a tab, an ideographic space: one definition of a space for every app.
        assert_eq!(key("Anne\u{a0} Marie"), "anne marie");
        assert_eq!(key("\tAnne\u{3000}Marie\n"), "anne marie");
    }

    #[test]
    fn every_letter_of_the_table_is_plain_and_the_ligatures_are_two_letters() {
        assert_eq!(key("àâäáçéèêëîïíôöóùûüúÿñ"), "aaaaceeeeiiiooouuuuyn");
        assert_eq!(key("Œuvre Æon"), "oeuvre aeon");
    }

    #[test]
    fn what_the_table_does_not_know_is_kept_as_it_is() {
        assert_eq!(key("Łukasz"), "łukasz");
        assert_eq!(key("李"), "李");
        assert_eq!(key(""), "");
        assert_eq!(key("   "), "");
    }

    #[test]
    fn a_name_with_an_initial_is_someone_else() {
        assert_ne!(key("Clément B."), key("Clément D."));
    }

    // Past the first plane, UTF-8 and UTF-16 do not sort the same: the core sorts by code point, so the phone and the
    // computer agree because they read this order and sort nothing themselves.
    #[test]
    fn keys_sort_by_code_point() {
        let (private_use, emoji) = (key("\u{e000}"), key("😀"));
        assert!(private_use < emoji);
    }

    #[test]
    fn people_take_the_colours_in_the_order_they_first_appear_oldest_meeting_first() {
        let newer = meeting("m20", 20, &["Lucas", "Nathan", "Adam"], &[]);
        let older = meeting("m10", 10, &["Clément", "Lucas"], &[]);
        let people = People::of([&newer, &older]);
        let colours: Vec<Option<u8>> = ["Clément", "Lucas", "Nathan", "Adam"].map(|name| colour(&people, name)).into();
        assert_eq!(colours, [Some(0), Some(1), Some(2), Some(3)]);
    }

    #[test]
    fn a_name_keeps_its_colour_whatever_its_case_accents_or_spaces() {
        let said = meeting("m10", 10, &["Lucas", "Clément"], &[]);
        let owned = meeting("m11", 11, &[], &["  clement ", "CLÉMENT"]);
        let people = People::of([&said, &owned]);
        assert_eq!((colour(&people, "  clement "), colour(&people, "CLÉMENT")), (Some(1), Some(1)));
    }

    #[test]
    fn an_owner_named_by_the_minutes_gets_a_colour_too() {
        let people = People::of([&meeting("m10", 10, &["Clément"], &["Zoé"])]);
        assert_eq!(colour(&people, "Zoé"), Some(1));
    }

    #[test]
    fn the_tenth_person_starts_the_colours_again() {
        let ten = ten();
        let people = People::of([&meeting("m10", 10, &refs(&ten), &[])]);
        assert_eq!(colour(&people, &ten[9]), Some(0));
    }

    #[test]
    fn in_a_meeting_the_second_of_two_alike_takes_the_next_colour_there_only() {
        let ten = ten();
        let all = meeting("m10", 10, &refs(&ten), &[]);
        let two = meeting("m11", 11, &[&ten[0], &ten[9]], &[]);
        let people = People::of([&all, &two]);
        assert_eq!(of_meeting(&people, "m11"), [(ten[0].clone(), 0), (ten[9].clone(), 1)]);
        assert_eq!(colour(&people, &ten[9]), Some(0));
    }

    // The people of a meeting are its own: anyone else keeps the colour of their person, wherever they are shown.
    #[test]
    fn someone_who_did_not_speak_keeps_their_own_colour_in_a_meeting() {
        let ten = ten();
        let all = meeting("m10", 10, &refs(&ten), &[]);
        let one = meeting("m11", 11, &[&ten[1]], &[]);
        let people = People::of([&all, &one]);
        assert_eq!(of_meeting(&people, "m11"), [(ten[1].clone(), 1)]);
        assert_eq!(colour(&people, &ten[2]), Some(2));
    }

    // Where nine people are already in a meeting, the tenth shares a colour: the initials tell them apart (DESIGN.md).
    #[test]
    fn past_nine_people_in_a_meeting_the_colours_come_round_again() {
        let ten = ten();
        let people = People::of([&meeting("m10", 10, &refs(&ten), &[])]);
        let colours: Vec<u8> = of_meeting(&people, "m10").into_iter().map(|(_, colour)| colour).collect();
        assert_eq!(colours, [0, 1, 2, 3, 4, 5, 6, 7, 8, 0]);
    }

    #[test]
    fn the_owners_offered_are_the_speakers_then_the_other_owners_of_the_meeting() {
        let people = People::of([&meeting("m1", 1, &["Lucas", "Nathan"], &["Nathan", "Adam"])]);
        let names: Vec<String> = of_meeting(&people, "m1").into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, ["Lucas", "Nathan", "Adam"]);
    }

    // A change from the Kotlin it replaces, which offered "Clément" and "clement" both.
    #[test]
    fn a_person_is_offered_once_in_the_spelling_the_meeting_first_wrote() {
        let people = People::of([&meeting("m1", 1, &["Clément"], &["clement", "Zoé", "CLEMENT", "clement"])]);
        assert_eq!(of_meeting(&people, "m1"), [("Clément".to_owned(), 0), ("Zoé".to_owned(), 1)]);
        assert_eq!(spellings(&people, "m1"), [vec!["clement".to_owned(), "CLEMENT".to_owned()], vec![]]);
    }

    // A change from the Kotlin it replaces, where only the speakers were kept apart: DESIGN.md says it of everyone.
    #[test]
    fn an_owner_who_did_not_speak_never_shares_a_colour_with_a_speaker_of_the_meeting() {
        let ten = ten();
        let all = meeting("m10", 10, &refs(&ten), &[]);
        let owned = meeting("m11", 11, &[&ten[0]], &[&ten[9]]);
        let people = People::of([&all, &owned]);
        assert_eq!(of_meeting(&people, "m11"), [(ten[0].clone(), 0), (ten[9].clone(), 1)]);
    }

    #[test]
    fn meetings_that_start_together_are_taken_in_the_order_of_their_identifier() {
        let a = meeting("m-a", 1, &["Zoé"], &[]);
        let b = meeting("m-b", 1, &["Adam"], &[]);
        for people in [People::of([&a, &b]), People::of([&b, &a])] {
            assert_eq!((colour(&people, "Zoé"), colour(&people, "Adam")), (Some(0), Some(1)));
        }
    }

    #[test]
    fn a_blank_name_is_nobody_and_a_meeting_that_names_nobody_is_left_out() {
        let blank = meeting("m1", 1, &["  ", "\u{a0}"], &["", " "]);
        let silent = meeting("m2", 2, &[], &[]);
        assert_eq!(People::of([&blank, &silent]), People::default());
    }

    #[test]
    fn a_typed_first_name_takes_the_spelling_the_meeting_knows() {
        let known = meeting("m1", 1, &["Clément"], &["Adam", "Nathan"]);
        let first = ActionId::of_rank(0);
        assert_eq!(spelling("clement".into(), &known, &first), "Clément");
        assert_eq!(spelling("NATHAN".into(), &known, &first), "Nathan");
        assert_eq!(spelling("Zoé".into(), &known, &first), "Zoé");
    }

    // A change from the Kotlin it replaces, where a name written badly stayed so once it was the action's.
    #[test]
    fn an_owner_written_again_is_not_held_to_its_own_former_spelling() {
        let badly = meeting("m1", 1, &[], &["clement"]);
        assert_eq!(spelling("Clément".into(), &badly, &ActionId::of_rank(0)), "Clément");
    }

    // The table as an app holds it, from what it was told alone.
    #[derive(Default)]
    struct App(People);

    impl App {
        fn hear(&mut self, change: Option<PeopleChange>) -> Option<People> {
            let change = change?;
            if change.whole {
                self.0 = People::default();
            }
            if let Some(colours) = change.colours {
                self.0.colours = colours;
            }
            for id in &change.gone {
                self.0.meetings.remove(id);
            }
            self.0.meetings.extend(change.meetings);
            Some(self.0.clone())
        }
    }

    fn id(name: &str) -> MeetingId {
        MeetingId::new(name).unwrap()
    }

    #[test]
    fn the_table_is_told_once_and_again_only_when_a_name_or_a_start_changes() {
        let (mut roster, mut app) = (Roster::default(), App::default());
        let first = meeting("m1", 1, &["Clément"], &[]);
        assert!(app.hear(roster.listed(std::slice::from_ref(&first))).is_some());
        assert_eq!(roster.listed(std::slice::from_ref(&first)), None, "nothing new");
        let retitled = Meeting { title: Some("Revue".into()), transcribed_ms: Some(60_000), ..first.clone() };
        assert_eq!(roster.changed(&retitled), None, "a title or a window heard names no one");
        let renamed = Meeting { speakers: vec!["Lucas".into()], ..first.clone() };
        assert!(app.hear(roster.changed(&renamed)).is_some());
        let second = meeting("m2", 2, &["Lucas"], &[]);
        assert_eq!(
            app.hear(roster.changed(&second)).map(|people| of_meeting(&people, "m2")),
            Some(vec![("Lucas".into(), 0)])
        );
        assert_eq!(roster.changed(&meeting("m3", 3, &[], &[])), None, "a meeting that names no one");
        assert_eq!(roster.removed(&[id("m9")]), None, "not a meeting of the table");
        assert_eq!(roster.removed(&[id("m3")]), None, "it named no one: nothing moved");
        let without = app.hear(roster.removed(&[id("m2")])).unwrap();
        assert_eq!((of_meeting(&without, "m1"), of_meeting(&without, "m2")), (vec![("Lucas".into(), 0)], vec![]));
        assert_eq!(app.hear(roster.removed(&[id("m1")])), Some(People::default()));
    }

    // Told in the size of what changed: the whole table once, then the meetings whose people moved, and the colours only
    // when one moved.
    #[test]
    fn a_change_tells_only_the_meetings_whose_people_moved() {
        let mut roster = Roster::default();
        let (a, b) = (meeting("m1", 1, &["Zoé"], &[]), meeting("m2", 2, &["Adam"], &[]));
        let first = roster.listed(&[a.clone(), b.clone()]).unwrap();
        assert!(first.whole && first.colours.is_some() && first.meetings.len() == 2);
        let joined = Meeting { speakers: vec!["Adam".into(), "Zoé".into()], ..b.clone() };
        let change = roster.changed(&joined).unwrap();
        assert!(!change.whole);
        assert_eq!(change.colours, None, "Zoé keeps her colour, Adam his");
        assert_eq!(change.meetings.keys().collect::<Vec<_>>(), [&id("m2")]);
        let new = roster.changed(&meeting("m3", 3, &["Inès"], &[])).unwrap();
        assert_eq!(new.colours.map(|colours| colours["Inès"]), Some(2), "a spelling the apps did not know");
        assert_eq!(roster.removed(&[id("m1")]).map(|change| change.gone), Some(vec![id("m1")]));
    }

    // A meeting moved to another start may give the people another order: the table follows it.
    #[test]
    fn a_meeting_that_starts_elsewhere_moves_the_colours_with_it() {
        let (mut roster, mut app) = (Roster::default(), App::default());
        let a = meeting("m1", 1, &["Zoé"], &[]);
        let b = meeting("m2", 2, &["Adam"], &[]);
        app.hear(roster.listed(&[a.clone(), b.clone()]));
        let moved = Meeting { started_at: b.started_at + Duration::days(1), ..a };
        let people = app.hear(roster.changed(&moved)).unwrap();
        assert_eq!((colour(&people, "Adam"), colour(&people, "Zoé")), (Some(0), Some(1)));
    }

    // While meetings are gathered, each is told with its people in the size of the meeting, and the table made whole
    // once at the end tells what it changes of that.
    #[test]
    fn meetings_gathered_are_told_one_by_one_and_the_table_made_once_at_the_end() {
        let (mut roster, mut app) = (Roster::default(), App::default());
        app.hear(roster.listed(&[meeting("m5", 5, &["Zoé"], &[])]));
        roster.gather();
        let older = meeting("m1", 1, &["Adam", "Zoé"], &[]);
        let met = app.hear(roster.changed(&older)).unwrap();
        assert_eq!(
            of_meeting(&met, "m1"),
            [("Adam".into(), 1), ("Zoé".into(), 0)],
            "the next colour, for the meantime"
        );
        assert_eq!(colour(&met, "Adam"), Some(1), "never a name without its colour");
        let end = app.hear(roster.gathered()).unwrap();
        assert_eq!(
            end,
            People::of([&older, &meeting("m5", 5, &["Zoé"], &[])]),
            "Adam came first: the colours move once"
        );
        assert_eq!(roster.gathered(), None, "told once");
        roster.gather();
        assert_eq!(roster.gathered(), None, "nothing received, nothing made");
    }

    #[test]
    fn gatherings_that_overlap_make_the_table_once_the_last_ends() {
        let mut roster = Roster::default();
        roster.listed(&[]);
        roster.gather();
        roster.gather();
        assert!(roster.changed(&meeting("m1", 1, &["Zoé"], &[])).is_some());
        assert_eq!(roster.gathered(), None, "another still gathers");
        assert_eq!(roster.gathered(), None, "the provisional table was the whole one");
        roster.gather();
        roster.changed(&meeting("m0", 0, &["Adam"], &[]));
        assert!(roster.gathered().is_some());
    }

    // Whatever comes, in or out of a gathering, the app holds what it was told, and that is the table made whole once no
    // gathering is open. Every name it was told has its colour.
    #[test]
    fn what_the_apps_hold_is_always_what_they_were_told_and_the_whole_table_after_a_gathering() {
        let names = ["Adam", "adam", "Zoé", "Zoe", "Inès", "Lucas", "Clément", "Nathan", "Amine", "Sadik", "Léa"];
        let mut draw = Draw(7);
        for _ in 0..crate::testing::cases(200) {
            let (mut roster, mut app) = (Roster::default(), App::default());
            let mut kept: BTreeMap<MeetingId, Meeting> = BTreeMap::new();
            app.hear(roster.listed(&[]));
            for _ in 0..30 {
                match draw.below(10) {
                    0 => roster.gather(),
                    1 => {
                        app.hear(roster.gathered());
                    }
                    2 => {
                        let gone = id(&format!("m{}", draw.below(8)));
                        kept.remove(&gone);
                        app.hear(roster.removed(&[gone]));
                    }
                    _ => {
                        let speakers: Vec<&str> = (0..draw.below(4)).map(|_| names[draw.below(names.len())]).collect();
                        let owners: Vec<&str> = (0..draw.below(2)).map(|_| names[draw.below(names.len())]).collect();
                        let changed =
                            meeting(&format!("m{}", draw.below(8)), draw.below(20) as i64, &speakers, &owners);
                        kept.insert(changed.id.clone(), changed.clone());
                        app.hear(roster.changed(&changed));
                        // The app shows the meeting next: each of its names has its colour by then.
                        for name in super::names(&changed, None) {
                            assert!(app.0.colours.contains_key(name), "{name} shown without its colour");
                        }
                    }
                }
                assert_eq!(Some(&app.0), roster.told.heard());
                for named in app.0.meetings.values().flatten() {
                    for name in std::iter::once(&named.name).chain(&named.other_spellings) {
                        assert!(app.0.colours.contains_key(name), "a name without its colour");
                    }
                }
                if roster.gathering == 0 {
                    assert_eq!(app.0, People::of(kept.values()));
                }
            }
        }
    }

    #[test]
    fn the_example_the_apps_read_is_the_table_the_core_makes() {
        let older = meeting("recorded-1", 1, &["Clément", "Lucas"], &["Zoé", "Clement"]);
        let newer = meeting("recorded-2", 2, &["Lucas"], &["clement"]);
        let silent = meeting("recorded-3", 3, &[], &[]);
        let fixture: Value = serde_json::from_str(FOR_THE_APPS).unwrap();
        let table = People::of([&newer, &silent, &older]);
        let told = crate::library::Event::People(PeopleChange::between(None, &table));
        assert_eq!(serde_json::to_value(told).unwrap(), fixture["event"]);
        let nobody = crate::library::Event::People(PeopleChange::between(None, &People::default()));
        assert_eq!(serde_json::to_value(nobody).unwrap(), fixture["nobody"]);
        // Then only what moved: Zoé speaks in the newer meeting, and the older leaves the table.
        let joined = meeting("recorded-2", 2, &["Lucas", "Zoé"], &["clement"]);
        let change = PeopleChange::between(Some(&table), &People::of([&joined, &silent]));
        assert_eq!(serde_json::to_value(crate::library::Event::People(change)).unwrap(), fixture["change"]);
    }
}
