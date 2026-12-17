// Who is who in the meetings, the same in every app: a person is told by the first name as it was written and never by
// the voice (product rule 4), so "clément", "Clément" and "Clement" are one person, whatever speaker said it. Each
// takes a colour in the order their name first appears. docs/adr/0024-personnes.md.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use time::UtcDateTime;

use crate::meeting::{ActionId, Meeting, MeetingId, MinutesState};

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
        made(&meetings.into_iter().map(Said::of).collect())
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

fn made(said: &BTreeMap<MeetingId, Said>) -> People {
    // The oldest first. The identifier settles a tie, so that the colours do not depend on the order of the list.
    let mut oldest: Vec<(&MeetingId, &Said)> = said.iter().collect();
    oldest.sort_by_key(|(id, said)| (said.started_at, *id));
    let mut ranks: HashMap<&str, u8> = HashMap::new();
    let mut colours = BTreeMap::new();
    for (key, name) in oldest.iter().flat_map(|(_, said)| &said.names) {
        let next = (ranks.len() % usize::from(PERSON_COLOURS)) as u8;
        let colour = *ranks.entry(key).or_insert(next);
        colours.entry(name.clone()).or_insert(colour);
    }
    let meetings = said
        .iter()
        .map(|(id, said)| (id.clone(), in_meeting(&said.names, &ranks)))
        .filter(|(_, named)| !named.is_empty())
        .collect();
    People { colours, meetings }
}

// Each person once, in the order of the names and in the spelling the meeting first wrote. Each keeps the colour of
// their person unless someone before took it, then takes the next one free, in this meeting only. Past nine people,
// the colours come round again.
fn in_meeting(names: &[(String, String)], ranks: &HashMap<&str, u8>) -> Vec<Named> {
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

// The table as the apps last heard it, and what it was made from. Held by the library under its lock of changes.
#[derive(Default)]
pub(crate) struct Roster {
    said: BTreeMap<MeetingId, Said>,
    told: Option<People>,
}

impl Roster {
    // Every meeting, as the list tells them: at launch, and when the samples are lent.
    pub(crate) fn listed(&mut self, meetings: &[Meeting]) -> Option<People> {
        self.said = meetings.iter().map(Said::of).collect();
        self.tell()
    }

    // A change that leaves the names and the start of a meeting as they were makes nothing again: a window heard, a
    // tick, a title.
    pub(crate) fn changed(&mut self, meeting: &Meeting) -> Option<People> {
        let (id, said) = Said::of(meeting);
        if self.said.get(&id) == Some(&said) {
            return None;
        }
        self.said.insert(id, said);
        self.tell()
    }

    pub(crate) fn removed(&mut self, meetings: &[MeetingId]) -> Option<People> {
        let before = self.said.len();
        self.said.retain(|id, _| !meetings.contains(id));
        if self.said.len() == before {
            return None;
        }
        self.tell()
    }

    // The table, when it is not the one the apps last heard.
    fn tell(&mut self) -> Option<People> {
        let people = made(&self.said);
        if self.told.as_ref() == Some(&people) {
            return None;
        }
        self.told = Some(people.clone());
        Some(people)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use time::Duration;
    use time::macros::utc_datetime;

    use super::*;
    use crate::meeting::testing::{meeting as made_up, written};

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

    #[test]
    fn the_table_is_told_once_and_again_only_when_a_name_or_a_start_changes() {
        let mut roster = Roster::default();
        let first = meeting("m1", 1, &["Clément"], &[]);
        assert!(roster.listed(std::slice::from_ref(&first)).is_some());
        assert_eq!(roster.listed(std::slice::from_ref(&first)), None, "nothing new");
        let retitled = Meeting { title: Some("Revue".into()), transcribed_ms: Some(60_000), ..first.clone() };
        assert_eq!(roster.changed(&retitled), None, "a title or a window heard names no one");
        let renamed = Meeting { speakers: vec!["Lucas".into()], ..first.clone() };
        assert!(roster.changed(&renamed).is_some());
        let second = meeting("m2", 2, &["Lucas"], &[]);
        assert_eq!(roster.changed(&second).map(|people| of_meeting(&people, "m2")), Some(vec![("Lucas".into(), 0)]));
        assert_eq!(roster.changed(&meeting("m3", 3, &[], &[])), None, "a meeting that names no one");
        assert_eq!(roster.removed(&[MeetingId::new("m9").unwrap()]), None, "not a meeting of the table");
        assert_eq!(roster.removed(&[MeetingId::new("m3").unwrap()]), None, "it named no one: nothing moved");
        let without = roster.removed(&[MeetingId::new("m2").unwrap()]).unwrap();
        assert_eq!((of_meeting(&without, "m1"), of_meeting(&without, "m2")), (vec![("Lucas".into(), 0)], vec![]));
        assert_eq!(roster.removed(&[MeetingId::new("m1").unwrap()]), Some(People::default()));
    }

    // A meeting moved to another start may give the people another order: the table follows it.
    #[test]
    fn a_meeting_that_starts_elsewhere_moves_the_colours_with_it() {
        let mut roster = Roster::default();
        let a = meeting("m1", 1, &["Zoé"], &[]);
        let b = meeting("m2", 2, &["Adam"], &[]);
        roster.listed(&[a.clone(), b.clone()]);
        let moved = Meeting { started_at: b.started_at + Duration::days(1), ..a };
        let people = roster.changed(&moved).unwrap();
        assert_eq!((colour(&people, "Adam"), colour(&people, "Zoé")), (Some(0), Some(1)));
    }

    #[test]
    fn the_example_the_apps_read_is_the_table_the_core_makes() {
        let older = meeting("recorded-1", 1, &["Clément", "Lucas"], &["Zoé", "Clement"]);
        let newer = meeting("recorded-2", 2, &["Lucas"], &["clement"]);
        let silent = meeting("recorded-3", 3, &[], &[]);
        let fixture: Value = serde_json::from_str(FOR_THE_APPS).unwrap();
        let told = crate::library::Event::People(People::of([&newer, &silent, &older]));
        assert_eq!(serde_json::to_value(told).unwrap(), fixture["event"]);
        let nobody = crate::library::Event::People(People::default());
        assert_eq!(serde_json::to_value(nobody).unwrap(), fixture["nobody"]);
    }
}
