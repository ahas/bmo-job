//! Tags: each stands in one account's list, and the items of that list name theirs in their `tags` label, ids
//! joined by commas (docs/api.md, "Tags").

use std::collections::BTreeSet;

use bmo_job_client::{Code, EventKind, Labels, NewTag, Tag, TagChange, TagColor, TagQuery};
use serde_json::json;
use sqlx::sqlite::SqliteRow;
use sqlx::{QueryBuilder, Row, Sqlite};

use super::events::{EventKeys, emit};
use super::goals::GoalList;
use super::{Store, Tx, stored};
use crate::refusal::Refusal;

/// The label of an item that names its tags.
const TAGS_LABEL: &str = "tags";

const TAG_COLUMNS: &str = "id, account, name, description, color, position";

/// `given` with runs of space made one, refused outside `least` to `most` characters.
fn text_of(field: &str, given: &str, least: usize, most: usize) -> Result<String, Refusal> {
  let text = given.split_whitespace().collect::<Vec<_>>().join(" ");
  if !(least..=most).contains(&text.chars().count()) {
    return Err(Refusal::bad_request(format!("The {field} is not {least} to {most} characters.")));
  }
  Ok(text)
}

fn name_of(given: &str) -> Result<String, Refusal> {
  text_of("name", given, 1, 40)
}

fn description_of(given: &str) -> Result<String, Refusal> {
  text_of("description", given, 0, 500)
}

fn tag_from(row: &SqliteRow) -> Result<Tag, Refusal> {
  Ok(Tag {
    id: row.try_get("id")?,
    account: row.try_get("account")?,
    name: row.try_get("name")?,
    description: row.try_get("description")?,
    color: stored(row.try_get("color")?, TagColor::parse)?,
    position: row.try_get("position")?,
  })
}

async fn find_tag(tx: &mut Tx, id: &str) -> Result<Tag, Refusal> {
  sqlx::query(&format!("SELECT {TAG_COLUMNS} FROM tags WHERE id = $1"))
    .bind(id)
    .fetch_optional(&mut **tx)
    .await?
    .map(|row| tag_from(&row))
    .transpose()?
    .ok_or_else(|| Refusal::not_found(format!("No tag {id:?} stands.")))
}

/// Refuses a name another tag of the account holds, whatever its case.
async fn free_name(tx: &mut Tx, tag: &Tag) -> Result<(), Refusal> {
  let others: Vec<String> = sqlx::query_scalar("SELECT name FROM tags WHERE account = $1 AND id <> $2")
    .bind(tag.account)
    .bind(&tag.id)
    .fetch_all(&mut **tx)
    .await?;
  let wanted = tag.name.to_lowercase();
  if others.iter().any(|name| name.to_lowercase() == wanted) {
    return Err(
      Refusal::new(Code::DuplicateTag, format!("The list already holds a tag named {:?}.", tag.name))
        .next("Use that tag, or choose another name."),
    );
  }
  Ok(())
}

/// Writes a tag's row, over the one of its key where one stands, and tells it as `kind`.
async fn save_tag(tx: &mut Tx, now: i64, kind: EventKind, tag: &Tag) -> Result<(), Refusal> {
  sqlx::query(&format!("INSERT OR REPLACE INTO tags ({TAG_COLUMNS}) VALUES ($1, $2, $3, $4, $5, $6)"))
    .bind(&tag.id)
    .bind(tag.account)
    .bind(&tag.name)
    .bind(&tag.description)
    .bind(tag.color.as_str())
    .bind(tag.position)
    .execute(&mut **tx)
    .await?;
  emit(tx, now, kind.as_str(), tag, &EventKeys::default()).await?;
  Ok(())
}

/// The tag ids an item's labels name.
fn named_tags(labels: &Labels) -> impl Iterator<Item = &str> {
  let named = labels.get(TAGS_LABEL).map(String::as_str).unwrap_or_default();
  named.split(',').map(str::trim).filter(|id| !id.is_empty())
}

/// Refuses a tag newly put on an item of a person's list that the list does not hold. Ids `before` named, and
/// the items of a scope's list or of none, are not judged.
pub(super) async fn refuse_tag_label(
  tx: &mut Tx,
  before: Option<&Labels>,
  labels: &Labels,
  list: Option<&GoalList>,
) -> Result<(), Refusal> {
  let Some(GoalList::Account(account)) = list else {
    return Ok(());
  };
  let had: BTreeSet<&str> = before.into_iter().flat_map(named_tags).collect();
  for id in named_tags(labels).filter(|id| !had.contains(id)) {
    let held: bool =
      sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM tags WHERE id = $1 AND account = $2)")
        .bind(id)
        .bind(account)
        .fetch_one(&mut **tx)
        .await?;
    if !held {
      return Err(
        Refusal::new(Code::UnknownTag, format!("No tag {id:?} stands in the item's list."))
          .next(format!("Read the list's tags with GET /tags?account={account}, then name their ids.")),
      );
    }
  }
  Ok(())
}

impl Store {
  /// The tags the filter picks out, in their lists' order.
  pub async fn tags(&self, query: &TagQuery) -> Result<Vec<Tag>, Refusal> {
    let mut select: QueryBuilder<Sqlite> = QueryBuilder::new(format!("SELECT {TAG_COLUMNS} FROM tags"));
    if let Some(account) = query.account {
      select.push(" WHERE account = ").push_bind(account);
    }
    select.push(" ORDER BY position, id");
    let mut tx = self.begin().await?;
    let rows = select.build().fetch_all(&mut *tx).await?;
    tx.commit().await?;
    rows.iter().map(tag_from).collect()
  }

  /// Makes a tag at the end of its account's list, kept only once `own` has written the person as its owner.
  pub async fn create_tag(
    &self,
    new: NewTag,
    own: impl AsyncFnOnce(&str, i64) -> Result<(), Refusal>,
  ) -> Result<Tag, Refusal> {
    let account = new.account.ok_or_else(|| Refusal::bad_request("A tag names the account it is for."))?;
    let name = name_of(&new.name)?;
    let description = description_of(&new.description)?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let id = sqlx::query_scalar("SELECT lower(hex(randomblob(10)))").fetch_one(&mut *tx).await?;
    let position =
      sqlx::query_scalar("SELECT COALESCE(MAX(position), 0.0) + 1.0 FROM tags WHERE account = $1")
        .bind(account)
        .fetch_one(&mut *tx)
        .await?;
    let tag = Tag {
      id,
      account,
      name,
      description,
      color: new.color,
      position,
    };
    free_name(&mut tx, &tag).await?;
    save_tag(&mut tx, now, EventKind::TagCreated, &tag).await?;
    own(&tag.id, account).await?;
    self.commit(tx).await?;
    Ok(tag)
  }

  pub async fn change_tag(&self, id: &str, change: TagChange) -> Result<Tag, Refusal> {
    let name = change.name.as_deref().map(name_of).transpose()?;
    let description = change.description.as_deref().map(description_of).transpose()?;
    let now = self.now();
    let mut tx = self.begin().await?;
    let mut tag = find_tag(&mut tx, id).await?;
    if let Some(name) = name {
      tag.name = name;
      free_name(&mut tx, &tag).await?;
    }
    tag.description = description.unwrap_or(tag.description);
    tag.color = change.color.unwrap_or(tag.color);
    tag.position = change.position.unwrap_or(tag.position);
    save_tag(&mut tx, now, EventKind::TagChanged, &tag).await?;
    self.commit(tx).await?;
    Ok(tag)
  }

  /// Deletes a tag; the items naming it keep their label.
  pub async fn delete_tag(&self, id: &str) -> Result<(), Refusal> {
    let now = self.now();
    let mut tx = self.begin().await?;
    find_tag(&mut tx, id).await?;
    sqlx::query("DELETE FROM tags WHERE id = $1").bind(id).execute(&mut *tx).await?;
    emit(
      &mut tx,
      now,
      EventKind::TagDeleted.as_str(),
      &json!({ "id": id }),
      &EventKeys::default(),
    )
    .await?;
    self.commit(tx).await
  }
}
