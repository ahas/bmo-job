//! Tags: a person's own list of them, and what an item's `tags` label may newly name (docs/api.md, "Tags").

use crate::support;
use crate::support::{OWNER, STRANGER, Service, build_item};

use std::collections::BTreeMap;

use bmo_job_client::{
  Frozen, ItemChange, JobClient, LeaseAsk, NewItem, NewTag, Tag, TagChange, TagColor, TagQuery,
};

fn new_tag(name: &str) -> NewTag {
  NewTag {
    account: None,
    name: name.to_owned(),
    description: String::new(),
    color: TagColor::Sky,
  }
}

async fn made(client: &JobClient, name: &str) -> Tag {
  client.create_tag(&new_tag(name)).await.expect("made")
}

async fn listed(client: &JobClient) -> Vec<String> {
  let page = client.tags(&TagQuery::default()).await.expect("listed");
  page.items.into_iter().map(|tag| tag.name).collect()
}

fn labelled(labels: &[(&str, &str)]) -> BTreeMap<String, String> {
  labels.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

fn tagged(account: i64, tags: &str) -> NewItem {
  NewItem {
    account: Some(account),
    labels: labelled(&[("tags", tags)]),
    ..build_item("a piece of the work")
  }
}

fn relabelled(labels: &[(&str, &str)]) -> ItemChange {
  ItemChange {
    labels: Some(labelled(labels)),
    ..ItemChange::default()
  }
}

#[tokio::test]
async fn a_person_makes_changes_and_deletes_their_own_tags_with_one_name_each() {
  let service = Service::start().await;
  let client = service.person(OWNER);
  let home = made(&client, "  Home   work ").await;
  assert_eq!((home.account, home.name.as_str(), home.position), (OWNER, "Home work", 1.0));
  assert!(service.accounts.written(OWNER, "owner", &format!("job/tag:{}", home.id)));
  let errand = made(&client, "Errand").await;

  let twice = client.create_tag(&new_tag("home WORK")).await.expect_err("taken");
  assert_eq!((twice.status(), twice.code()), (Some(422), Some("duplicate-tag")));
  let rename = TagChange {
    name: Some("HOME work".into()),
    ..TagChange::default()
  };
  let taken = client.change_tag(&errand.id, &rename).await.expect_err("taken");
  assert_eq!(taken.code(), Some("duplicate-tag"));
  let own_name = client.change_tag(&home.id, &rename).await.expect("its own name in another case");
  assert_eq!(own_name.name, "HOME work");

  client.delete_tag(&errand.id).await.expect("deleted");
  assert_eq!(listed(&client).await, ["HOME work"]);
}

#[tokio::test]
async fn another_person_s_tags_are_neither_seen_nor_changed() {
  let service = Service::start().await;
  let mine = made(&service.person(OWNER), "Home").await;
  let stranger = service.person(STRANGER);

  assert!(listed(&stranger).await.is_empty());
  let named = stranger
    .tags(&TagQuery {
      account: Some(OWNER),
    })
    .await
    .expect("listed");
  assert!(named.items.is_empty());
  let changed = stranger.change_tag(&mine.id, &TagChange::default()).await.expect_err("not theirs");
  assert_eq!(changed.code(), Some("forbidden"));
  let deleted = stranger.delete_tag(&mine.id).await.expect_err("not theirs");
  assert_eq!(deleted.code(), Some("forbidden"));
  let elsewhere = NewTag {
    account: Some(OWNER),
    ..new_tag("Planted")
  };
  let planted = stranger.create_tag(&elsewhere).await.expect_err("not their list");
  assert_eq!(planted.code(), Some("forbidden"));
  assert_eq!(listed(&service.person(OWNER)).await, ["Home"]);
}

#[tokio::test]
async fn an_item_takes_only_the_tags_its_account_s_list_holds() {
  let service = Service::start().await;
  let client = service.client();
  let refused = client.create_item(&tagged(OWNER, "gone")).await.expect_err("an empty list holds none");
  assert_eq!((refused.status(), refused.code()), (Some(422), Some("unknown-tag")));

  let mine = made(&service.person(OWNER), "Home").await;
  let theirs = made(&service.person(STRANGER), "Home").await;
  let item = client.create_item(&tagged(OWNER, &mine.id)).await.expect("raised");
  let both = format!("{},{}", mine.id, theirs.id);
  let refused = client
    .change_item(item.id, &relabelled(&[("tags", &both)]))
    .await
    .expect_err("another account's");
  assert_eq!(refused.code(), Some("unknown-tag"));

  service.person(OWNER).delete_tag(&mine.id).await.expect("deleted");
  let next = made(&service.person(OWNER), "Away").await;
  let kept = format!("{},{}", mine.id, next.id);
  let changed = client
    .change_item(item.id, &relabelled(&[("tags", &kept), ("note", "kept")]))
    .await
    .expect("an id already on the item is not judged");
  assert_eq!(changed.labels.get("tags"), Some(&kept));

  let scoped = NewItem {
    scope: Some("project:7".into()),
    ..tagged(OWNER, "anything")
  };
  client.create_item(&scoped).await.expect("a scope's tags are not judged here");
}

#[tokio::test]
async fn an_item_a_lease_holds_is_still_tagged() {
  let service = Service::start().await;
  let tag = made(&service.person(OWNER), "Home").await;
  let item = service
    .person(OWNER)
    .create_item(&build_item("a piece of the work"))
    .await
    .expect("raised");
  let ask = LeaseAsk {
    queue_name: "build".into(),
    holder_name: "taker".into(),
    ttl_ms: 60_000,
    frozen: Some(Frozen {
      labels: vec!["goal".into()],
      ..Frozen::default()
    }),
    ..LeaseAsk::default()
  };
  service
    .client()
    .take_lease(&ask, &support::AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");

  let changed = service
    .person(OWNER)
    .change_item(item.id, &relabelled(&[("tags", &tag.id)]))
    .await
    .expect("tagged while leased");
  assert_eq!(changed.labels.get("tags"), Some(&tag.id));
}
