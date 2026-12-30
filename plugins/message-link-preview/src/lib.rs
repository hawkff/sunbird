//! Inspired by Valenced's Message Link Preview.

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   discord::get_as,
   entities::Message,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell as Column,
      sql,
   },
   types::Place,
   ui::{
      Action,
      Choice,
      Component,
      MessageAction,
      Mounted,
      Node,
      Text,
      TextStyle,
      add_message_action,
      open_page,
      toast,
   },
};
use sunbird_sdk::Event;

struct Preview {
   link:          Link,
   target_author: Option<u64>,
   _hooks:        Vec<Subscription>,
   page:          Option<Mounted>,
}

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
   static PREVIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
   static GENERATION: Cell<u32> = const { Cell::new(0) };
}

fn close() {
   GENERATION.set(GENERATION.get().wrapping_add(1));
   PREVIEW.set(None);
}

fn snowflake(text: &str) -> Option<u64> {
   let id = text.parse::<u64>().ok()?;
   (id != 0 && text == id.to_string()).then_some(id)
}

fn ordinary(message: &Value) -> bool {
   // Only HAS_THREAD and SUPPRESS_NOTIFICATIONS may accompany plain text.
   const ALLOWED: u64 = (1 << 5) | (1 << 12);
   let Some(flags) = message.get("flags") else {
      return false;
   };
   flags.kind() == Kind::Number
      && flags.unsigned().is_some_and(|bits| bits & !ALLOWED == 0)
      && message
         .get("attachments")
         .is_none_or(|files| files.kind() == Kind::Array && files.items().is_empty())
}

#[derive(Clone, Copy)]
struct Link {
   guild:   u64,
   channel: u64,
   source:  u64,
   author:  u64,
   target:  u64,
}

impl Link {
   fn parse(message: &Message) -> Option<Self> {
      let text = message.content()?;
      let path = text.trim().strip_prefix("https://discord.com/channels/")?;
      let (guild, rest) = path.split_once('/')?;
      let (channel, target) = rest.split_once('/')?;
      let guild = if guild == "@me" { 0 } else { snowflake(guild)? };
      let channel = snowflake(channel)?;
      let target = snowflake(target)?;
      let source = message.id()?;
      let author = message.author()?.id()?;
      if source == 0
         || author == 0
         || source == target
         || message.channel()? != channel
         || message.guild().is_some_and(|id| id != guild)
         || !ordinary(&message.json())
      {
         return None;
      }
      Some(Self {
         guild,
         channel,
         source,
         author,
         target,
      })
   }

   // History messages can omit guild_id. Phoenix keys channels by guild (zero
   // for DMs) and keeps ignored non-friends here even when Discord's
   // relationships endpoint doesn't.
   async fn visible(&self, user: u64, author: u64) -> bool {
      let query = "SELECT CAST(m.v AS TEXT), CAST(r.v AS TEXT) FROM meta m JOIN channels c ON c.k \
                   = ? LEFT JOIN relationships r ON r.k IN (?, ?) WHERE m.k = 'me'";
      let args = vec![
         format!("{:020}:{:020}", self.guild, self.channel),
         format!("{:020}", self.author),
         format!("{author:020}"),
      ];
      let Ok(rows) = sql(query.to_owned(), args).await else {
         // The SQLite error can include the account's cache path.
         write(Level::Warn, "Preview cache query failed");
         return false;
      };
      !rows.rows.is_empty()
         && rows.rows.iter().all(|row| {
            let [Column::Text(me), relation] = row.as_slice() else {
               return false;
            };
            if Value::parse(me).and_then(|v| v.get("id")?.unsigned()) != Some(user) {
               return false;
            }
            match relation {
               Column::Null => true,
               Column::Text(raw) => {
                  Value::parse(raw).is_some_and(|rel| {
                     matches!(
                        rel.get("type").and_then(|kind| kind.unsigned()),
                        Some(0 | 1 | 3 | 4)
                     ) && rel
                        .get("user_ignored")
                        .is_none_or(|flag| flag.boolean() == Some(false))
                  })
               },
               _ => false,
            }
         })
   }

   fn watch(self, tag: u32) -> Result<Preview, GatewayError> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let here = Filter {
         channel: Some(self.channel),
         ..all
      };
      let hooks = vec![
         subscribe(tag, Event::MessageUpdate.name(), here)?,
         subscribe(tag, Event::MessageDelete.name(), here)?,
         subscribe(tag, Event::MessageDeleteBulk.name(), here)?,
         subscribe(tag, Event::RelationshipAdd.name(), all)?,
         subscribe(tag, Event::RelationshipUpdate.name(), all)?,
         subscribe(tag, Event::ChannelDelete.name(), all)?,
         subscribe(tag, Event::GuildDelete.name(), all)?,
      ];
      Ok(Preview {
         link:          self,
         target_author: None,
         _hooks:        hooks,
         page:          None,
      })
   }

   async fn fetch(&self, tag: u32, user: u64) -> Option<(u64, String)> {
      let current = || GENERATION.get() == tag && current_user() == Some(user);
      if !self.visible(user, self.author).await || !current() {
         return None;
      }
      let path = format!(
         "/channels/{}/messages?around={}&limit=1",
         self.channel, self.target
      );
      let response = get_as(user, path)
         .await
         .inspect_err(|err| write(Level::Warn, &format!("Preview request: {}", err.name())))
         .ok()?;
      if response.status != 200 || !current() {
         return None;
      }
      let messages = Value::parse(&response.body)?.items();
      let [message] = messages.as_slice() else {
         return None;
      };
      if message.get("id")?.text()? != self.target.to_string()
         || message.get("channel_id")?.text()? != self.channel.to_string()
         || message.get("guild_id").is_some_and(|id| {
            if id.kind() == Kind::Null {
               self.guild != 0
            } else {
               id.unsigned() != Some(self.guild)
            }
         })
         || !ordinary(message)
      {
         return None;
      }
      let author = message.get("author")?;
      let id = snowflake(&author.get("id")?.text()?)?;
      let name = author.get("username")?.text()?;
      let text = message.get("content")?.text()?;
      if name.trim().is_empty()
         || name.chars().count() > 32
         || name.contains(char::is_control)
         || text.trim().is_empty()
         || sensitive(&text)
         || !self.visible(user, id).await
      {
         return None;
      }
      let mut chars = text.chars();
      let mut excerpt: String = chars.by_ref().take(320).collect();
      if chars.next().is_some() {
         excerpt.push('…');
      }
      Some((id, format!("{name}: {excerpt}")))
   }
}

fn sensitive(text: &str) -> bool {
   let lower = text.to_ascii_lowercase();
   ["||", "`", "e2e-key", "e2e-backup.", "private key-----"]
      .into_iter()
      .any(|marker| lower.contains(marker))
      || lower.split("e2e.").skip(1).any(|suffix| {
         suffix
            .as_bytes()
            .first()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
      })
}

struct MessageLinkPreview;

#[sunbird_sdk::plugin(
   platform: ["mobile", "linux"],
   grants: [gateway, discord_read],
   description: "Preview a Discord message linked in the same channel from the message menu",
   version: "1.0.0",
   author: "hawkff",
   enabled: false,
)]
impl Plugin for MessageLinkPreview {
   async fn init() -> Result<(), String> {
      let action = add_message_action(0, &MessageAction {
         row:         Choice {
            label:  "Preview linked message".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      })?;
      ACTION.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      Link::parse(message).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      close();
      let (Some(link), Some(user)) = (Link::parse(message), current_user()) else {
         return;
      };
      let tag = GENERATION.get();
      let preview = match link.watch(tag) {
         Ok(preview) => preview,
         Err(err) => {
            write(
               Level::Warn,
               &format!("Preview subscription: {}", err.name()),
            );
            toast("Preview unavailable");
            return;
         },
      };
      PREVIEW.set(Some(preview));
      let text = link.fetch(tag, user).await;
      if GENERATION.get() != tag {
         return;
      }
      if current_user() != Some(user) {
         close();
         return;
      }
      let page = text.and_then(|(author, value)| {
         let text = Component::Text(Text {
            value,
            style: TextStyle::Body,
            color: None,
         });
         Node::create(tag, &text)
            .and_then(|root| open_page("Message Link Preview", &root))
            .inspect_err(|err| write(Level::Warn, &format!("Preview page: {}", err.name())))
            .ok()
            .map(|page| (author, page))
      });
      let Some((author, page)) = page else {
         close();
         toast("Preview unavailable");
         return;
      };
      PREVIEW.with_borrow_mut(|preview| {
         if let Some(preview) = preview {
            preview.target_author = Some(author);
            preview.page = Some(page);
         }
      });
      defer(tag, user);
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      if GENERATION.get() != tag {
         return;
      }
      let Some((link, target_author)) =
         PREVIEW.with_borrow(|preview| preview.as_ref().map(|p| (p.link, p.target_author)))
      else {
         return;
      };
      let invalidate = match payload.event().parse() {
         Ok(Event::MessageUpdate | Event::MessageDelete) => {
            payload
               .id()
               .is_none_or(|id| id == link.source || id == link.target)
         },
         Ok(Event::MessageDeleteBulk) => {
            payload.json().get("ids").is_none_or(|ids| {
               ids.kind() != Kind::Array
                  || ids.items().iter().any(|id| {
                     id.unsigned()
                        .is_none_or(|id| id == link.source || id == link.target)
                  })
            })
         },
         Ok(Event::RelationshipAdd | Event::RelationshipUpdate) => {
            payload.id().is_none_or(|id| {
               id == link.author || target_author.is_none_or(|author| author == id)
            })
         },
         Ok(Event::ChannelDelete) => payload.id() == Some(link.channel),
         Ok(Event::GuildDelete) => payload.id() == Some(link.guild),
         _ => true,
      };
      if invalidate {
         close();
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      if matches!(event, ui_handler::Event::Dismissed) && GENERATION.get() == tag {
         close();
      }
   }

   async fn account_switched(_user: u64) {
      close();
   }

   // Phones don't signal switches and a replaced desktop page may not report
   // dismissal.
   async fn deferred(tag: u32, user: u64) {
      for _ in 0..60 {
         sleep(1000).await;
         if GENERATION.get() != tag {
            return;
         }
         if current_user() != Some(user) {
            break;
         }
      }
      close();
   }
}
