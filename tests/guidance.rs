//! The words this service's lines open on stand in the pieces it declares for the agents' prompts.

const TAGS: &str = include_str!("../deploy/guidance/chat-tags.md");
const REACHES: &str = include_str!("../deploy/guidance/worker-reaches.md");

#[test]
fn every_tag_of_an_item_or_a_job_is_told() {
  for said in ["[job]", "[notice]", "[queue]", "[agents]", "[item]", "[question]"] {
    assert!(TAGS.contains(said), "{said} is not told");
  }
}

#[test]
fn the_note_added_to_an_item_is_told() {
  assert!(REACHES.contains("`Note on the item`"), "the note's line is not told");
}
