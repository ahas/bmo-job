//! The ended items, grouped and paged (docs/api.md, "Items", 「The ended items」).

use std::collections::{BTreeMap, HashMap, HashSet};

use bmo_job_client::{EndedItems, EndedItemsQuery, EndedList, Item, ItemState};
use sqlx::{QueryBuilder, Row, Sqlite};

use super::goals::service_scoped;
use super::items::{ITEM_COLUMNS, filter_label, item_from};
use super::{Store, Tx, listed, page_limit, stored, to_json};
use crate::refusal::Refusal;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listing {
  Done,
  Dropped,
  Carried,
}

#[derive(Debug)]
struct Candidate {
  id: i64,
  listing: Listing,
  group: String,
  place: (i64, i64, i64),
}

/// The ended items a query picks out, before the page is taken of those the caller views.
#[derive(Debug)]
pub struct Ended {
  candidates: Vec<Candidate>,
  groups: Vec<String>,
  open: HashSet<String>,
  keep: HashSet<i64>,
  limit: i64,
}

impl Ended {
  /// The candidates' keys.
  pub fn ids(&self) -> Vec<i64> {
    self.candidates.iter().map(|candidate| candidate.id).collect()
  }

  /// Narrows the candidates to the keys of `viewed`, so no other one is answered or counted.
  pub fn retain(&mut self, viewed: &HashSet<i64>) {
    self.candidates.retain(|candidate| viewed.contains(&candidate.id));
  }

  // The keys a list's page takes, highest first, and how many the list holds under each group.
  fn paged(&self, listing: Listing) -> (Vec<i64>, BTreeMap<String, i64>) {
    let mut under: BTreeMap<String, i64> = self.groups.iter().map(|group| (group.clone(), 0)).collect();
    let mut listed: Vec<&Candidate> =
      self.candidates.iter().filter(|candidate| candidate.listing == listing).collect();
    listed.sort_by_key(|candidate| std::cmp::Reverse(candidate.id));
    let mut page = Vec::new();
    for candidate in listed {
      let count = under.entry(candidate.group.clone()).or_default();
      let kept = listing == Listing::Done && self.keep.contains(&candidate.id);
      if kept || (self.open.contains(&candidate.group) && *count < self.limit) {
        page.push(candidate.id);
      }
      *count += 1;
    }
    (page, under)
  }

  fn carried(&self) -> Vec<i64> {
    let mut carried: Vec<&Candidate> = self
      .candidates
      .iter()
      .filter(|candidate| candidate.listing == Listing::Carried)
      .collect();
    carried.sort_by_key(|candidate| candidate.place);
    carried.iter().map(|candidate| candidate.id).collect()
  }
}

// The names of a comma-separated list of groups, an empty part naming the group "".
fn named_groups(text: &str) -> impl Iterator<Item = String> {
  text.split(',').map(|name| name.trim().to_owned())
}

/// Each merged item and each item one was merged into, by key: its state and where it was merged.
async fn merges(tx: &mut Tx) -> Result<HashMap<i64, (ItemState, Option<i64>)>, Refusal> {
  let rows = sqlx::query(
    "SELECT id, state, merged_into FROM items WHERE merged_into IS NOT NULL \
     OR id IN (SELECT merged_into FROM items WHERE merged_into IS NOT NULL)",
  )
  .fetch_all(&mut **tx)
  .await?;
  rows
    .iter()
    .map(|row| {
      let state = stored(row.try_get("state")?, ItemState::parse)?;
      Ok((row.try_get("id")?, (state, row.try_get("merged_into")?)))
    })
    .collect()
}

// Whether the item merged into `into` still waits on its carrier: the first item along its merges that was not
// merged itself has not ended. One that cannot be followed carries nothing.
fn still_carried(into: i64, merges: &HashMap<i64, (ItemState, Option<i64>)>) -> bool {
  let mut seen = HashSet::new();
  let mut at = into;
  while seen.insert(at) {
    match merges.get(&at) {
      None => return false,
      Some((_, Some(next))) => at = *next,
      Some((state, None)) => return !state.is_final(),
    }
  }
  false
}

async fn read_in_order(tx: &mut Tx, ids: &[i64]) -> Result<Vec<Item>, Refusal> {
  let rows = sqlx::query(&format!(
    "SELECT {ITEM_COLUMNS} FROM items WHERE id IN (SELECT value FROM json_each($1))"
  ))
  .bind(to_json(ids))
  .fetch_all(&mut **tx)
  .await?;
  let mut read = HashMap::new();
  for row in &rows {
    let item = item_from(row)?;
    read.insert(item.id, item);
  }
  Ok(ids.iter().filter_map(|id| read.remove(id)).collect())
}

impl Store {
  /// The ended items `query` picks out, each placed in its list and group.
  pub async fn ended(&self, query: &EndedItemsQuery) -> Result<Ended, Refusal> {
    let limit = page_limit(query.limit)?;
    let keep = listed("keep", query.keep.as_deref(), |id| id.parse::<i64>().ok())?;
    let mut groups = vec![String::new()];
    let open = match &query.groups {
      None => HashSet::from([String::new()]),
      Some(named) => {
        groups.extend(named_groups(named));
        query.open.as_deref().map(|open| named_groups(open).collect()).unwrap_or_default()
      }
    };
    let by = query.by.as_ref().filter(|_| query.groups.is_some());

    let mut select: QueryBuilder<Sqlite> = QueryBuilder::new(
      "SELECT id, state, scope, merged_into, priority, position, \
       (SELECT json_each.value FROM json_each(items.labels) WHERE json_each.key = ",
    );
    select.push_bind(by.cloned()).push(") AS grouped FROM items WHERE state IN (");
    let mut list = select.separated(", ");
    for state in [ItemState::Done, ItemState::Dropped, ItemState::Merged] {
      list.push_bind(state.as_str());
    }
    select.push(")");
    if let Some(queue) = &query.queue_name {
      select.push(" AND queue_name = ").push_bind(queue.clone());
    }
    if let Some(label) = &query.label {
      filter_label(&mut select, label);
    }

    let mut tx = self.begin().await?;
    let rows = select.build().fetch_all(&mut *tx).await?;
    let merges = merges(&mut tx).await?;
    tx.commit().await?;

    let mut candidates = Vec::new();
    for row in &rows {
      let scope: Option<&str> = row.try_get("scope")?;
      if query.service_scoped == Some(false) && scope.is_some_and(service_scoped) {
        continue;
      }
      let id = row.try_get("id")?;
      let listing = match (stored(row.try_get("state")?, ItemState::parse)?, row.try_get("merged_into")?) {
        (ItemState::Dropped, _) => Listing::Dropped,
        (_, Some(into)) if still_carried(into, &merges) => Listing::Carried,
        _ => Listing::Done,
      };
      let grouped: Option<String> = row.try_get("grouped")?;
      let group = grouped.map(|value| value.trim().to_owned()).filter(|value| groups.contains(value));
      candidates.push(Candidate {
        id,
        listing,
        group: group.unwrap_or_default(),
        place: (row.try_get("priority")?, row.try_get("position")?, id),
      });
    }
    Ok(Ended {
      candidates,
      groups,
      open,
      keep: keep.into_iter().collect(),
      limit,
    })
  }

  /// The lists of `ended`, each item of a page read whole.
  pub async fn ended_items(&self, ended: &Ended) -> Result<EndedItems, Refusal> {
    let (done, done_under) = ended.paged(Listing::Done);
    let (dropped, dropped_under) = ended.paged(Listing::Dropped);
    let mut tx = self.begin().await?;
    let answered = EndedItems {
      done: EndedList {
        items: read_in_order(&mut tx, &done).await?,
        under: done_under,
      },
      dropped: EndedList {
        items: read_in_order(&mut tx, &dropped).await?,
        under: dropped_under,
      },
      carried: read_in_order(&mut tx, &ended.carried()).await?,
    };
    tx.commit().await?;
    Ok(answered)
  }
}
