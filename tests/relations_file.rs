//! The relations the service's design declares (`relations.toml`): every line reads, stands in the service's own
//! namespace, names a subject a declaration takes, and is a relation its object takes.

use bmo_job::declared;
use bmo_job::relations::NAMESPACE;

const RELATIONS: [&str; 6] = ["owner", "editor", "viewer", "member", "admin", "act_for"];
const KIND_WIDE: [&str; 4] = ["viewer", "editor", "member", "act_for"];

#[test]
fn every_line_reads_and_says_why() {
  let lines = declared::designed().expect("the relations read");
  assert!(!lines.is_empty());
  for line in &lines {
    assert!(!line.why.trim().is_empty(), "{line:?} says no why");
    assert!(RELATIONS.contains(&line.relation.as_str()), "{line:?} names no relation");
  }
}

#[test]
fn every_object_stands_in_the_services_own_namespace() {
  for line in declared::designed().expect("the relations read") {
    let (namespace, kept) = line.object.split_once('/').unwrap_or_default();
    assert_eq!(namespace, NAMESPACE, "{line:?} is no object of this service");
    let (kind, id) = kept.split_once(':').unwrap_or_default();
    let named = |name: &str| {
      !name.is_empty()
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
    };
    assert!(named(kind) && (id == "*" || named(id)), "{line:?} names its object badly");
  }
}

#[test]
fn every_subject_is_one_a_declaration_takes() {
  for line in declared::designed().expect("the relations read") {
    let subject = line.subject.as_str();
    let service = subject.strip_prefix("service:").is_some_and(|namespace| {
      !namespace.is_empty()
        && namespace
          .chars()
          .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c))
    });
    let object = subject
      .split_once('/')
      .is_some_and(|(namespace, kept)| !namespace.is_empty() && kept.contains(':'));
    assert!(
      service || object || matches!(subject, "service:?" | "public:anyone" | "user:*" | "system:root"),
      "{line:?} names a subject a declaration never takes"
    );
  }
}

#[test]
fn a_whole_kind_takes_only_the_relations_a_kind_takes() {
  for line in declared::designed().expect("the relations read") {
    if line.object.ends_with(":*") {
      assert!(KIND_WIDE.contains(&line.relation.as_str()), "{line:?}");
    }
  }
}

// One line missing stops every attached service that asks for it at once.
#[test]
fn every_right_an_attached_service_may_ask_for_is_open() {
  let lines = declared::designed().expect("the relations read");

  for (relation, object) in [
    ("editor", "job/item:*"),
    ("editor", "job/queue:*"),
    ("editor", "job/goal:*"),
    ("editor", "job/tag:*"),
    ("editor", "job/service:root"),
    ("act_for", "job/user:*"),
  ] {
    assert!(
      lines
        .iter()
        .any(|line| line.subject == "service:?" && line.relation == relation && line.object == object),
      "{relation} {object} is not open"
    );
  }
}
