use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    FeedUpdated { feed_id: i64, new_items: usize },
    FeedFailed { feed_id: i64, error: String },
    ItemUpdated { item_id: i64 },
    FeedsChanged,
    RecipesChanged,
}
