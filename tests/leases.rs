//! Leases through the real server: the next item or the one named, raced for, held to their queue's state,
//! renewed, given back and run out (docs/api.md, "Leases").

use crate::support;

use bmo_job_client::{
  Frozen, ItemChange, ItemField, ItemState, ItemsRelabel, LeaseAsk, LeaseQuery, LeaseRenewal, LeaseWait,
  NewHold, NewItem, QueueChange, QueueState, ReplacedHold, RunningWork,
};

use support::{START, Service};

fn ask(queue: &str, holder: &str) -> LeaseAsk {
  LeaseAsk {
    queue_name: queue.to_owned(),
    holder_name: holder.to_owned(),
    ttl_ms: 60_000,
    ..LeaseAsk::default()
  }
}

const AT_ONCE: LeaseWait = LeaseWait { wait_ms: None };

#[tokio::test]
async fn the_next_open_item_is_taken_and_nothing_waiting_answers_none() {
  let service = Service::start().await;
  let client = service.client();
  assert!(client.take_lease(&ask("build", "taker"), &AT_ONCE).await.expect("answered").is_none());

  let first = service.open_item("build", "first").await;
  service.open_item("build", "second").await;
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");
  assert_eq!((lease.item_id, lease.holder_name.as_str()), (first.id, "taker"));
  assert_eq!((lease.expires_at, lease.item.state), (START + 60_000, ItemState::Leased));
  assert_eq!(lease.item.lease_id, Some(lease.id));

  let standing = client.leases(&LeaseQuery::default()).await.expect("listed");
  assert_eq!(standing.items.len(), 1);
  let other = LeaseQuery {
    holder_name: Some("someone else".to_owned()),
    ..LeaseQuery::default()
  };
  assert!(client.leases(&other).await.expect("listed").items.is_empty());
}

#[tokio::test]
async fn the_lowest_priority_is_taken_first_and_a_negative_one_goes_before_zero() {
  let service = Service::start().await;
  let client = service.client();
  service.open_item("build", "plain").await;
  let later = service.open_item("build", "later").await;
  let urgent = service.open_item("build", "urgent").await;
  for (item, priority) in [(later.id, 3), (urgent.id, -2)] {
    let change = ItemChange {
      priority: Some(priority),
      ..ItemChange::default()
    };
    client.change_item(item, &change).await.expect("prioritised");
  }
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");
  assert_eq!(lease.item_id, urgent.id);
}

#[tokio::test]
async fn harnesses_told_of_one_item_race_and_one_wins() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "raced").await;
  let named = |holder: &str| LeaseAsk {
    item_id: Some(item.id),
    ..ask("build", holder)
  };
  let first = client.take_lease(&named("first"), &AT_ONCE).await.expect("taken").expect("a lease");
  assert_eq!(first.item_id, item.id);
  let second = client.take_lease(&named("second"), &AT_ONCE).await.expect_err("taken first by another");
  assert_eq!((second.status(), second.code()), (Some(409), Some("conflict")));

  let elsewhere = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(item.id),
        ..ask("docs", "x")
      },
      &AT_ONCE,
    )
    .await;
  assert_eq!(elsewhere.expect_err("not in that queue").code(), Some("bad-request"));
  let unknown = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(9_999),
        ..ask("build", "x")
      },
      &AT_ONCE,
    )
    .await;
  assert_eq!(unknown.expect_err("no such item").code(), Some("unknown-item"));
}

#[tokio::test]
async fn an_assigned_item_goes_only_to_its_assignee() {
  let service = Service::start().await;
  let client = service.client();
  let mine = service.open_item("build", "mine").await;
  let assigned = ItemChange {
    assignee_name: Some(Some("builder".to_owned())),
    ..ItemChange::default()
  };
  client.change_item(mine.id, &assigned).await.expect("assigned");
  assert!(client.take_lease(&ask("build", "anyone"), &AT_ONCE).await.expect("answered").is_none());
  let as_builder = LeaseAsk {
    assignee_name: Some("builder".to_owned()),
    ..ask("build", "builder-1")
  };
  let lease = client.take_lease(&as_builder, &AT_ONCE).await.expect("answered").expect("a lease");
  assert_eq!(lease.item_id, mine.id);
}

#[tokio::test]
async fn a_paused_or_held_queue_gives_no_lease_until_it_opens() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "waiting").await;
  let paused = client
    .change_queue(
      "build",
      &QueueChange {
        state: Some(QueueState::Paused),
        ..QueueChange::default()
      },
    )
    .await
    .expect("paused");
  assert_eq!((paused.state, paused.open_count), (QueueState::Paused, 1));
  assert!(client.take_lease(&ask("build", "taker"), &AT_ONCE).await.expect("answered").is_none());
  let named = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(item.id),
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await;
  let named = named.expect_err("the queue is paused");
  assert_eq!(named.code(), Some("queue-not-open"));
  assert!(
    named
      .refusal()
      .and_then(|refusal| refusal.next.as_deref())
      .is_some_and(|next| next.contains("/queues/build"))
  );

  let held = QueueChange {
    state: Some(QueueState::Open),
    holds: Some(vec![ReplacedHold {
      id: None,
      reason: "a release is going out".to_owned(),
      actor_name: "operator".to_owned(),
      until: Some(START + 1_000),
    }]),
  };
  client.change_queue("build", &held).await.expect("held");
  assert!(client.take_lease(&ask("build", "taker"), &AT_ONCE).await.expect("answered").is_none());

  service.pass(1_000).await;
  assert!(client.queue("build").await.expect("read").holds.is_empty(), "the hold ran out");
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");
  assert_eq!(lease.item_id, item.id);
}

// A pause, and a move of a leased item, take no running work down: each answer says the work runs to its end,
// the lease stands through the pause, and a change that meets no lease says nothing of running work (docs/api.md,
// Items, "While leased", and Queues).
#[tokio::test]
async fn a_change_meeting_a_lease_answers_that_its_work_runs_to_its_end() {
  let service = Service::start().await;
  let client = service.client();
  service.open_item("build", "running").await;
  let waiting = service.open_item("build", "waiting").await;
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");

  let paused = QueueChange {
    state: Some(QueueState::Paused),
    ..QueueChange::default()
  };
  let paused = client.change_queue("build", &paused).await.expect("paused");
  assert_eq!(paused.running_work, Some(RunningWork::RunToEnd));
  assert_eq!(client.lease(lease.id).await.expect("the lease stands").item_id, lease.item_id);
  assert_eq!(
    client.queue("build").await.expect("read").running_work,
    None,
    "a read says nothing of it"
  );

  let renamed = ItemChange {
    title: Some("waiting, renamed".to_owned()),
    ..ItemChange::default()
  };
  assert_eq!(client.change_item(waiting.id, &renamed).await.expect("changed").running_work, None);

  let held = ItemChange {
    state: Some(ItemState::Held),
    reason: Some("the owner wants it later".to_owned()),
    ..ItemChange::default()
  };
  let held = client.change_item(lease.item_id, &held).await.expect("held");
  assert_eq!((held.state, held.running_work), (ItemState::Held, Some(RunningWork::RunToEnd)));

  let opened = QueueChange {
    state: Some(QueueState::Open),
    ..QueueChange::default()
  };
  assert_eq!(client.change_queue("build", &opened).await.expect("opened").running_work, None);
}

#[tokio::test]
async fn a_wait_ends_when_an_item_opens() {
  let service = Service::start().await;
  let client = service.client();
  let waiting = {
    let client = client.clone();
    tokio::spawn(async move {
      client
        .take_lease(
          &ask("build", "taker"),
          &LeaseWait {
            wait_ms: Some(60_000),
          },
        )
        .await
    })
  };
  let item = service.open_item("build", "arrives").await;
  let lease = waiting.await.expect("the wait ends").expect("answered").expect("a lease");
  assert_eq!(lease.item_id, item.id);
}

#[tokio::test]
async fn a_lease_is_renewed_given_back_and_run_out() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "held for a while").await;
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");

  service.pass(30_000).await;
  let renewed = client
    .renew_lease(
      lease.id,
      &LeaseRenewal {
        ttl_ms: 60_000,
        frozen: None,
      },
    )
    .await
    .expect("renewed");
  assert_eq!(renewed.expires_at, START + 90_000);
  let refused = client
    .renew_lease(
      lease.id,
      &LeaseRenewal {
        ttl_ms: 10,
        frozen: None,
      },
    )
    .await
    .expect_err("too short");
  assert_eq!(refused.code(), Some("bad-request"));

  client.release_lease(lease.id).await.expect("given back");
  assert_eq!(client.item(item.id).await.expect("read").state, ItemState::Open);
  assert_eq!(client.release_lease(lease.id).await.expect_err("ended").code(), Some("gone"));

  let again = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");
  service.pass(59_999).await;
  assert_eq!(client.item(item.id).await.expect("read").state, ItemState::Leased);
  service.pass(1).await;
  let lapsed = client.item(item.id).await.expect("read");
  assert_eq!((lapsed.state, lapsed.lease_id), (ItemState::Open, None));
  assert_eq!(client.lease(again.id).await.expect_err("ran out").code(), Some("gone"));
  let renew = client
    .renew_lease(
      again.id,
      &LeaseRenewal {
        ttl_ms: 60_000,
        frozen: None,
      },
    )
    .await;
  assert_eq!(renew.expect_err("ran out").status(), Some(410));
}

#[tokio::test]
async fn holding_an_item_ends_its_lease_and_a_leased_item_stays_in_its_queue() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "paused work").await;
  let lease = client
    .take_lease(&ask("build", "taker"), &AT_ONCE)
    .await
    .expect("answered")
    .expect("a lease");
  let elsewhere = ItemChange {
    queue_name: Some("docs".to_owned()),
    ..ItemChange::default()
  };
  assert_eq!(
    client.change_item(item.id, &elsewhere).await.expect_err("leased").code(),
    Some("conflict")
  );
  let held = ItemChange {
    state: Some(ItemState::Held),
    reason: Some("waits on a decision".to_owned()),
    ..ItemChange::default()
  };
  let held = client.change_item(item.id, &held).await.expect("held");
  assert_eq!((held.state, held.lease_id), (ItemState::Held, None));
  assert_eq!(client.lease(lease.id).await.expect_err("ended").code(), Some("gone"));
  let refused = client
    .create_item(&NewItem {
      title: "x".into(),
      goal: "the work of x".into(),
      queue_name: "no spaces allowed".into(),
      ..NewItem::default()
    })
    .await;
  assert_eq!(refused.expect_err("a queue name").code(), Some("bad-request"));
}

#[tokio::test]
async fn what_a_lease_holds_fixed_stays_until_the_holder_lets_it_go() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "fixed work").await;
  let labelled = |pairs: &[(&str, &str)]| ItemChange {
    labels: Some(pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()),
    ..ItemChange::default()
  };
  client
    .change_item(item.id, &labelled(&[("kind", "a"), ("note", "x")]))
    .await
    .expect("labelled");
  let frozen = Frozen {
    fields: vec![ItemField::Scope],
    labels: vec!["kind".to_owned(), "size".to_owned()],
    reason: Some("run 7 started as kind a".to_owned()),
  };
  let lease = client
    .take_lease(
      &LeaseAsk {
        frozen: Some(frozen.clone()),
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await
    .expect("answered")
    .expect("a lease");
  assert_eq!(lease.frozen.as_ref(), Some(&frozen));

  let refused = |change: ItemChange| {
    let client = client.clone();
    async move { client.change_item(item.id, &change).await.expect_err("held fixed") }
  };
  let moved = refused(labelled(&[("kind", "b"), ("note", "x")])).await;
  assert_eq!((moved.status(), moved.code()), (Some(409), Some("item-frozen")));
  let said = moved.to_string();
  assert!(said.contains(&format!("lease {}", lease.id)) && said.contains("label kind"), "{said}");
  assert!(said.contains("run 7 started as kind a"), "{said}");
  let next = moved.refusal().and_then(|refusal| refusal.next.as_deref()).unwrap_or_default();
  assert!(next.contains("hold the item"), "{next}");
  let added = refused(labelled(&[("kind", "a"), ("note", "x"), ("size", "1")])).await;
  assert_eq!(added.code(), Some("item-frozen"));
  let rescoped = refused(ItemChange {
    scope: Some(Some("elsewhere".to_owned())),
    ..ItemChange::default()
  })
  .await;
  assert_eq!(rescoped.code(), Some("item-frozen"));
  let held_and_moved = refused(ItemChange {
    state: Some(ItemState::Held),
    reason: Some("waits on a decision".to_owned()),
    ..labelled(&[("kind", "b"), ("note", "x")])
  })
  .await;
  assert_eq!(held_and_moved.code(), Some("item-frozen"));

  let free = ItemChange {
    brief: Some("more words".to_owned()),
    ..labelled(&[("kind", "a"), ("note", "y")])
  };
  let changed = client.change_item(item.id, &free).await.expect("nothing fixed touched");
  assert_eq!((changed.brief.as_str(), changed.labels["note"].as_str()), ("more words", "y"));

  let empty_key = LeaseRenewal {
    ttl_ms: 60_000,
    frozen: Some(Some(Frozen {
      labels: vec![" ".to_owned()],
      ..Frozen::default()
    })),
  };
  assert_eq!(
    client.renew_lease(lease.id, &empty_key).await.expect_err("empty key").code(),
    Some("bad-request")
  );
  let kept = client
    .renew_lease(
      lease.id,
      &LeaseRenewal {
        ttl_ms: 60_000,
        frozen: None,
      },
    )
    .await
    .expect("renewed");
  assert_eq!(kept.frozen.as_ref(), Some(&frozen));
  let let_go = client
    .renew_lease(
      lease.id,
      &LeaseRenewal {
        ttl_ms: 60_000,
        frozen: Some(None),
      },
    )
    .await
    .expect("renewed");
  assert_eq!(let_go.frozen, None);
  let relabelled = client
    .change_item(item.id, &labelled(&[("kind", "b")]))
    .await
    .expect("nothing held fixed");
  assert_eq!(relabelled.labels["kind"], "b");
}

// Several items' labels changed at once (docs/api.md, Items, `PATCH /items`): each item's keys merged with those
// given, a key given null taken off; a leased item keeps what its lease holds fixed and comes back refused with why,
// the rest changing all the same.
#[tokio::test]
async fn several_items_labels_change_at_once_and_a_leased_one_keeps_what_its_lease_holds() {
  let service = Service::start().await;
  let client = service.client();
  let first = service.open_item("build", "first").await;
  let second = service.open_item("build", "second").await;
  let held = service.open_item("build", "held").await;
  let labelled = |pairs: &[(&str, &str)]| ItemChange {
    labels: Some(pairs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()),
    ..ItemChange::default()
  };

  for item in [&first, &second, &held] {
    client
      .change_item(item.id, &labelled(&[("model", "model-a"), ("note", "x")]))
      .await
      .expect("labelled");
  }

  // The third is leased, its model held fixed.
  let lease = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(held.id),
        frozen: Some(Frozen {
          fields: vec![],
          labels: vec!["model".to_owned()],
          reason: None,
        }),
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await
    .expect("answered")
    .expect("a lease");

  let relabel = ItemsRelabel {
    ids: vec![first.id, second.id, held.id],
    labels: [("model".to_owned(), Some("model-b".to_owned())), ("note".to_owned(), None)]
      .into_iter()
      .collect(),
  };
  let answered = client.relabel_items(&relabel).await.expect("answered");
  let labels_of = |item: &bmo_job_client::Item| item.labels.clone().into_iter().collect::<Vec<_>>();

  assert_eq!(answered.changed.iter().map(|item| item.id).collect::<Vec<_>>(), [first.id, second.id]);
  // The items stand in the queue, so the waiting reason they carry survives both the replacement and the merge.
  assert!(answered.changed.iter().all(|item| labels_of(item)
    == [
      ("model".to_owned(), "model-b".to_owned()),
      ("wait-reason".to_owned(), "approved".to_owned())
    ]));
  assert_eq!(answered.refused.len(), 1);
  assert_eq!(
    (answered.refused[0].item_id, answered.refused[0].code.as_str()),
    (held.id, "item-frozen")
  );
  assert!(
    answered.refused[0].error.contains(&format!("lease {}", lease.id)),
    "{}",
    answered.refused[0].error
  );

  // A call naming no item, an item twice, or no label is refused whole.
  for wrong in [
    ItemsRelabel {
      ids: vec![],
      labels: relabel.labels.clone(),
    },
    ItemsRelabel {
      ids: vec![first.id, first.id],
      labels: relabel.labels.clone(),
    },
    ItemsRelabel {
      ids: vec![first.id],
      labels: Default::default(),
    },
  ] {
    assert_eq!(client.relabel_items(&wrong).await.expect_err("refused").code(), Some("bad-request"));
  }
}

fn hold(reason: &str) -> NewHold {
  NewHold {
    reason: reason.to_owned(),
    actor_name: "operator".to_owned(),
    until: None,
  }
}

// Holds are added and released one at a time, each named by the key the service gives it, so a release takes the
// one hold it names and leaves the rest standing; the queue gives a lease once none stands (docs/api.md, Queues).
#[tokio::test]
async fn one_hold_is_added_and_released_by_its_key_the_others_standing() {
  let service = Service::start().await;
  let client = service.client();
  service.open_item("build", "waiting").await;

  let first = client.add_hold("build", &hold("a release is going out")).await.expect("held");
  let second = client.add_hold("build", &hold("the disk is full")).await.expect("held again");
  let keys: Vec<i64> = second.holds.iter().map(|hold| hold.id).collect();
  assert_eq!(
    keys,
    [first.holds[0].id, first.holds[0].id + 1],
    "each hold takes a key past the others"
  );

  let released = client.release_hold("build", keys[0]).await.expect("released");
  assert_eq!(released.holds.len(), 1);
  assert_eq!(released.holds[0].reason, "the disk is full", "the other hold stands");
  assert!(client.take_lease(&ask("build", "taker"), &AT_ONCE).await.expect("answered").is_none());

  let gone = client.release_hold("build", keys[0]).await.expect_err("released already");
  assert_eq!(gone.code(), Some("not-found"));
  let blank = client.add_hold("build", &hold(" ")).await.expect_err("a blank reason");
  assert_eq!(blank.code(), Some("bad-request"));
  let nowhere = client.add_hold("nowhere", &hold("no such queue")).await.expect_err("no queue");
  assert_eq!(nowhere.code(), Some("not-found"));

  client.release_hold("build", keys[1]).await.expect("released the last");
  assert!(client.take_lease(&ask("build", "taker"), &AT_ONCE).await.expect("answered").is_some());

  let again = client.add_hold("build", &hold("held once more")).await.expect("held once more");
  assert_eq!(again.holds[0].id, keys[1] + 1, "a key released is never given again");
}

// A whole replacement read back and sent again keeps each hold under its key, and a hold it adds takes a new one.
#[tokio::test]
async fn a_whole_replacement_keeps_the_keys_of_the_holds_it_carries_on() {
  let service = Service::start().await;
  let client = service.client();
  service.open_item("build", "waiting").await;
  let read = client.add_hold("build", &hold("a release is going out")).await.expect("held");
  let carried = &read.holds[0];
  let mut given: Vec<ReplacedHold> = read
    .holds
    .iter()
    .map(|hold| ReplacedHold {
      id: Some(hold.id),
      reason: hold.reason.clone(),
      actor_name: hold.actor_name.clone(),
      until: hold.until,
    })
    .collect();
  given.push(ReplacedHold {
    id: Some(carried.id),
    reason: "the same key twice".to_owned(),
    actor_name: "operator".to_owned(),
    until: None,
  });
  let change = QueueChange {
    state: None,
    holds: Some(given),
  };

  let replaced = client.change_queue("build", &change).await.expect("replaced");
  let keys: Vec<i64> = replaced.holds.iter().map(|hold| hold.id).collect();
  assert_eq!(
    keys,
    [carried.id, carried.id + 1],
    "the carried hold keeps its key, the repeat takes a new one"
  );
}

// The lease's end keeps its reason on the item it puts back in the queue (docs/api.md, "Its waiting reason"):
// the giving back writes `lease-released`, the running out writes `lease-expired`, each over the reason an
// earlier event left, except the reason a job's end wrote before the lease ended, which stands as it was.

#[tokio::test]
async fn a_lease_given_back_writes_lease_released_on_its_item() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "given back").await;
  let lease = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(item.id),
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await
    .expect("answered")
    .expect("a lease");

  client.release_lease(lease.id).await.expect("given back");

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(stood.state, ItemState::Open);
  assert_eq!(
    stood.labels.get("wait-reason").map(String::as_str),
    Some("lease-released"),
    "the giving back writes its reason over the approval that opened the item"
  );
}

#[tokio::test]
async fn a_lease_run_out_writes_lease_expired_on_its_item() {
  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "run out").await;
  client
    .take_lease(
      &LeaseAsk {
        item_id: Some(item.id),
        ttl_ms: 1_000,
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await
    .expect("answered")
    .expect("a lease");
  service.pass(1_001).await;

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(stood.state, ItemState::Open);
  assert_eq!(stood.labels.get("wait-reason").map(String::as_str), Some("lease-expired"));
}

#[tokio::test]
async fn a_job_ends_reason_stands_across_the_leases_end() {
  use std::collections::BTreeMap;

  let service = Service::start().await;
  let client = service.client();
  let item = service.open_item("build", "the job's end reason").await;
  client
    .relabel_items(&ItemsRelabel {
      ids: vec![item.id],
      labels: BTreeMap::from([("wait-reason".to_owned(), Some("close-wait".to_owned()))]),
    })
    .await
    .expect("the job's end kept its reason");

  let lease = client
    .take_lease(
      &LeaseAsk {
        item_id: Some(item.id),
        ..ask("build", "taker")
      },
      &AT_ONCE,
    )
    .await
    .expect("answered")
    .expect("a lease");
  client.release_lease(lease.id).await.expect("given back");

  let stood = client.item(item.id).await.expect("read");

  assert_eq!(
    stood.labels.get("wait-reason").map(String::as_str),
    Some("close-wait"),
    "the reason a job's end wrote before the lease ended stands as it was written"
  );
}
