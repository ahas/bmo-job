//! The items whose owner relation the account service is still to be told (docs/schema.md, `owners_unwritten`).

use super::Store;
use crate::refusal::Refusal;

impl Store {
  /// Up to `limit` items past key `after` whose owner relation is still to be written, lowest key first, each
  /// with whether the item still stands and the account it is for: none for one holding no account, the platform's
  /// own.
  pub async fn owners_unwritten(
    &self,
    after: i64,
    limit: i64,
  ) -> Result<Vec<(i64, bool, Option<i64>)>, Refusal> {
    Ok(
      sqlx::query_as(
        "SELECT owners_unwritten.item_id, items.id IS NOT NULL, items.account FROM owners_unwritten \
         LEFT JOIN items ON items.id = owners_unwritten.item_id WHERE owners_unwritten.item_id > $1 \
         ORDER BY owners_unwritten.item_id LIMIT $2",
      )
      .bind(after)
      .bind(limit)
      .fetch_all(&self.pool)
      .await?,
    )
  }

  /// Lets `item_id` go from the items whose owner relation is still to be written.
  pub async fn owner_written(&self, item_id: i64) -> Result<(), Refusal> {
    sqlx::query("DELETE FROM owners_unwritten WHERE item_id = $1")
      .bind(item_id)
      .execute(&self.pool)
      .await?;
    Ok(())
  }
}
