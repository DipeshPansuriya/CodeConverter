//! welds models. Table names carry their quotes: welds quotes a column name, but a table name only
//! when it holds a space, and PostgreSQL folds an unquoted `Articles` to `articles`.
use crate::conv::*;
use welds::WeldsModel;

// The attribute takes a literal only, so the quoted names are written per dialect by the generator.
#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"Persons\""))]
#[cfg_attr(feature = "mssql", welds(table = "[Persons]"))]
pub struct Person {
    #[welds(primary_key)]
    #[welds(rename = "PersonId")]
    pub id: i32,
    #[welds(rename = "Username")]
    pub username: String,
    #[welds(rename = "Email")]
    pub email: String,
    #[welds(rename = "Bio")]
    pub bio: Option<String>,
    #[welds(rename = "Image")]
    pub image: Option<String>,
    #[welds(rename = "Hash")]
    pub hash: Vec<u8>,
    #[welds(rename = "Salt")]
    pub salt: Vec<u8>,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"Articles\""))]
#[cfg_attr(feature = "mssql", welds(table = "[Articles]"))]
#[welds(BelongsTo(author, Person, "AuthorPersonId"))]
#[welds(HasMany(comments, Comment, "ArticleId"))]
#[welds(HasMany(tags, ArticleTag, "ArticleId"))]
#[welds(HasMany(favorites, ArticleFavorite, "ArticleId"))]
pub struct Article {
    #[welds(primary_key)]
    #[welds(rename = "ArticleId")]
    pub id: i32,
    #[welds(rename = "Slug")]
    pub slug: String,
    #[welds(rename = "Title")]
    pub title: String,
    #[welds(rename = "Description")]
    pub description: Option<String>,
    #[welds(rename = "Body")]
    pub body: String,
    #[welds(rename = "AuthorPersonId")]
    pub author_id: Option<i32>,
    #[welds(rename = "CreatedAt")]
    pub created: TUtc,
    #[welds(rename = "UpdatedAt")]
    pub updated: TUtc,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"Comments\""))]
#[cfg_attr(feature = "mssql", welds(table = "[Comments]"))]
#[welds(BelongsTo(author, Person, "AuthorId"))]
pub struct Comment {
    #[welds(primary_key)]
    #[welds(rename = "CommentId")]
    pub id: i32,
    #[welds(rename = "Body")]
    pub body: String,
    #[welds(rename = "AuthorId")]
    pub author_id: i32,
    #[welds(rename = "ArticleId")]
    pub article_id: i32,
    #[welds(rename = "CreatedAt")]
    pub created: TUtc,
    #[welds(rename = "UpdatedAt")]
    pub updated: TUtc,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"Tags\""))]
#[cfg_attr(feature = "mssql", welds(table = "[Tags]"))]
pub struct Tag {
    #[welds(primary_key)]
    #[welds(rename = "TagId")]
    pub id: String,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"ArticleTags\""))]
#[cfg_attr(feature = "mssql", welds(table = "[ArticleTags]"))]
pub struct ArticleTag {
    #[welds(primary_key)]
    #[welds(rename = "ArticleId")]
    pub article_id: i32,
    #[welds(primary_key)]
    #[welds(rename = "TagId")]
    pub tag_id: String,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"ArticleFavorites\""))]
#[cfg_attr(feature = "mssql", welds(table = "[ArticleFavorites]"))]
#[welds(BelongsTo(person, Person, "PersonId"))]
pub struct ArticleFavorite {
    #[welds(primary_key)]
    #[welds(rename = "ArticleId")]
    pub article_id: i32,
    #[welds(primary_key)]
    #[welds(rename = "PersonId")]
    pub person_id: i32,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"FollowedPeople\""))]
#[cfg_attr(feature = "mssql", welds(table = "[FollowedPeople]"))]
pub struct FollowedPeople {
    #[welds(primary_key)]
    #[welds(rename = "ObserverId")]
    pub observer_id: i32,
    #[welds(primary_key)]
    #[welds(rename = "TargetId")]
    pub target_id: i32,
}

#[derive(Debug, Clone, WeldsModel)]
#[cfg_attr(not(feature = "mssql"), welds(table = "\"Samples\""))]
#[cfg_attr(feature = "mssql", welds(table = "[Samples]"))]
pub struct Sample {
    #[welds(primary_key)]
    #[welds(rename = "SampleId")]
    pub id: i32,
    #[welds(rename = "Code")]
    pub code: String,
    #[welds(rename = "Amount")]
    pub amount: TDec,
    #[welds(rename = "Extra")]
    pub extra: Option<TDec>,
    #[welds(rename = "Legacy")]
    pub legacy: TNaive,
    #[welds(rename = "Precise")]
    pub precise: TUtc,
    #[welds(rename = "Zoned")]
    pub zoned: TOff,
    #[welds(rename = "Ref")]
    pub guid: TGuid,
    #[welds(rename = "Active")]
    pub active: bool,
    #[welds(rename = "Kind")]
    pub kind: i32,
    #[welds(rename = "LongText")]
    pub long_text: String,
    #[welds(rename = "Title")]
    pub title: String,
    #[welds(rename = "Note")]
    pub note: Option<String>,
}
