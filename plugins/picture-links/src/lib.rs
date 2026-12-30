//! Inspired by Picture Links for Valenced.

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   entities::Message,
   host::{
      current_user,
      running_on,
   },
   json::Value,
   stores::{
      Cell as Column,
      sql,
   },
   types::{
      Place,
      Platform,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Image,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      add_message_action,
      open_image,
      open_page,
      toast,
   },
};

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
   static PRESS: Cell<u32> = const { Cell::new(0) };
}

const VIEW: &str = "View profile or server picture";

// History messages can omit guild_id, so use the server prefix of the channel
// key. Android's system SQLite doesn't guarantee JSON functions.
const PICTURES: &str = "SELECT CAST(m.v AS TEXT), CAST(u.v AS TEXT), g.k, CAST(g.v AS TEXT) FROM \
                        meta m LEFT JOIN users u ON u.k = ? LEFT JOIN guilds g ON g.k = \
                        COALESCE(NULLIF(?, ''), (SELECT substr(k, 1, 20) FROM channels WHERE \
                        substr(k, -20) = ? LIMIT 1)) WHERE m.k = 'me'";

struct Picture {
   title: &'static str,
   image: Image,
}

struct Page {
   _mounted: Mounted,
   me:       u64,
   choices:  Vec<Picture>,
}

// Reserve a root and three button tags per press so late events can't pick a
// newer picture.
fn reset() -> u32 {
   let press = PRESS.get().wrapping_add(4);
   PRESS.set(press);
   PAGE.set(None);
   press
}

fn author_id(message: &Message) -> Option<u64> {
   message.author()?.id().filter(|id| *id != 0)
}

fn show(me: u64, mut choices: Vec<Picture>) -> Result<(), UiError> {
   let tag = PRESS.get();
   let (title, root) = if choices.len() == 1
      && let Some(picture) = choices.pop()
   {
      if !matches!(running_on(), Platform::Android | Platform::Ios) {
         if current_user() == Some(me) {
            open_image(&picture.image.url)?;
         }
         return Ok(());
      }
      (
         picture.title,
         Node::create(tag, &Component::Image(picture.image))?,
      )
   } else {
      let root = Node::create(
         tag,
         &Component::Column(Stack {
            gap:   Space::Sm,
            align: Align::Stretch,
            wrap:  false,
         }),
      )?;
      for (offset, picture) in (1..).zip(&choices) {
         let button = Component::Button(Button {
            label:    picture.title.to_owned(),
            icon:     None,
            style:    ButtonStyle::Secondary,
            active:   false,
            disabled: false,
         });
         root.insert(&Node::create(tag + offset, &button)?, None);
      }
      (VIEW, root)
   };
   if current_user() == Some(me) {
      PAGE.set(Some(Page {
         _mounted: open_page(title, &root)?,
         me,
         choices,
      }));
   }
   Ok(())
}

fn json(column: &Column) -> Option<Value> {
   match column {
      Column::Text(text) => Value::parse(text),
      _ => None,
   }
}

fn image_hash(row: &Value, field: &str) -> Option<String> {
   let hash = row.get(field)?.text()?;
   let hex = hash.strip_prefix("a_").unwrap_or(&hash);
   (hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())).then_some(hash)
}

async fn pictures(message: &Message, author: u64, me: u64) -> Result<Vec<Picture>, &'static str> {
   let key = |id: u64| format!("{id:020}");
   let rows = sql(PICTURES.to_owned(), vec![
      key(author),
      message.guild().map(key).unwrap_or_default(),
      message.channel().map(key).unwrap_or_default(),
   ])
   .await
   .map_err(|_| "Couldn't read cached pictures")?;
   let Some([account, user, guild, server]) = rows.rows.first().map(Vec::as_slice) else {
      return Err("Couldn't read cached pictures");
   };
   if json(account).and_then(|row| row.get("id")?.unsigned()) != Some(me) {
      return Err("No picture cache for this account");
   }
   let cached = json(user);
   let sender = message.json().get("author");
   let profile = |field: &str| {
      cached
         .iter()
         .chain(&sender)
         .find_map(|row| image_hash(row, field))
   };
   let mut found = Vec::new();
   let mut add = |title: &'static str, path: &str, id: u64, hash: &str, height| {
      let ext = if hash.starts_with("a_") { "gif" } else { "png" };
      found.push(Picture {
         title,
         image: Image {
            url: format!("https://cdn.discordapp.com/{path}/{id}/{hash}.{ext}?size=2048"),
            width: 300,
            height,
         },
      });
   };
   if let Some(hash) = profile("avatar") {
      add("Author avatar", "avatars", author, &hash, 300);
   }
   if let Some(hash) = profile("banner") {
      add("Profile banner", "banners", author, &hash, 120);
   }
   if let Column::Text(key) = guild
      && let Ok(id) = key.parse::<u64>()
      && id != 0
      && let Some(hash) = json(server).and_then(|row| image_hash(&row.get("properties")?, "icon"))
   {
      add("Server icon", "icons", id, &hash, 300);
   }
   Ok(found)
}

struct PictureLinks;

#[sunbird_sdk::plugin(
   platform: ["android", "ios", "windows-x86_64", "linux-x86_64"],
   grants: [gateway],
   description: "Enlarges cached avatars, profile banners and server icons from the message menu",
   version: "1.0.0",
   author: "hawkff",
   enabled: false,
)]
impl Plugin for PictureLinks {
   async fn init() -> Result<(), String> {
      let action = add_message_action(0, &MessageAction {
         row:         Choice {
            label:  VIEW.to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      })
      .map_err(|err| err.name())?;
      ACTION.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      author_id(message).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(author), Some(me)) = (author_id(message), current_user()) else {
         return;
      };
      let press = reset();
      let result = pictures(message, author, me).await;
      if PRESS.get() != press || current_user() != Some(me) {
         return;
      }
      match result {
         Err(reason) => toast(reason),
         Ok(found) if found.is_empty() => toast("No pictures cached for this message"),
         Ok(found) => {
            if let Err(err) = show(me, found) {
               toast(&format!("Couldn't show picture: {}", err.name()));
            }
         },
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      let offset = tag.wrapping_sub(PRESS.get());
      if offset == 0 && matches!(event, Event::Dismissed) {
         reset();
      } else if (1..=3).contains(&offset) && matches!(event, Event::Press) {
         let Some(Page { me, choices, .. }) = PAGE.take() else {
            return;
         };
         reset();
         if let Some(picture) = choices.into_iter().nth((offset - 1) as usize)
            && let Err(err) = show(me, vec![picture])
         {
            toast(&format!("Couldn't show picture: {}", err.name()));
         }
      }
   }

   async fn account_switched(_user: u64) {
      reset();
   }
}
