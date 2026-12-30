mod split;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   messages::{
      composer_text_in,
      composer_visible,
      insert_composer_in_if_empty,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      choose,
      current_place,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

const GLYPH: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" "##,
   r##"d="M3 3h18v3H3zm0 5h12v2H3zm0 6h18v3H3zm0 5h12v2H3z"/></svg>"##,
);

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Composer,
   Dialog,
   Draft,
   Preview,
   Previous,
   Next,
   Stage,
   Discard,
}

struct Page {
   _mounted: Mounted,
   root:     Node,
   preview:  Option<Node>,
}

enum View {
   Review(Page),
   Staged,
   Retained,
}

struct Draft {
   id:      u64,
   user:    u64,
   channel: u64,
   updated: u64,
   text:    String,
   parts:   Vec<String>,
   index:   usize,
   view:    View,
}

thread_local! {
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   static DRAFT: RefCell<Option<Draft>> = const { RefCell::new(None) };
   static PRESS: Cell<u64> = const { Cell::new(0) };
}

fn column() -> Result<Node, UiError> {
   Node::create(
      Hook::Dialog.into(),
      &Component::Column(Stack {
         gap:   Space::Sm,
         align: Align::Stretch,
         wrap:  false,
      }),
   )
}

fn button(tag: Hook, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag.into(),
      &Component::Button(Button {
         label: label.to_owned(),
         icon: (tag == Hook::Composer).then(|| Icon::Svg(GLYPH.to_owned())),
         style,
         active: false,
         disabled: false,
      }),
   )
}

impl Page {
   fn open(text: &str) -> Result<Self, UiError> {
      let root = column()?;
      root.insert(
         &Node::create(
            Hook::Draft.into(),
            &Component::Input(Input {
               initial:     text.to_owned(),
               placeholder: "Type or paste a draft (up to 32 KiB)".to_owned(),
               style:       InputStyle::Plain,
               multiline:   true,
            }),
         )?,
         None,
      );
      root.insert(
         &button(Hook::Preview, "Preview parts", ButtonStyle::Primary)?,
         None,
      );
      root.insert(
         &button(Hook::Discard, "Discard local draft", ButtonStyle::Danger)?,
         None,
      );
      let dialog = Dialog {
         title:    "Split draft".to_owned(),
         subtitle: Some(
            "Local plain text, not encrypted. Closing this review or 10 minutes of inactivity \
             discards the copy. Staging keeps it. Press Split draft in an empty box to insert a \
             staged part. Nothing is sent."
               .to_owned(),
         ),
         size:     DialogSize::Large,
      };
      Ok(Self {
         _mounted: open_dialog(&dialog, &root, None)?,
         root,
         preview: None,
      })
   }

   fn clear(&mut self) {
      if let Some(old) = self.preview.take() {
         self.root.remove(&old);
      }
   }

   fn show(&mut self, parts: &[String], index: usize) -> Result<(), UiError> {
      let part = parts.get(index).ok_or(UiError::Invalid)?;
      let preview = column()?;
      let label = format!(
         "Stage part {} of {} ({}/{})",
         index + 1,
         parts.len(),
         part.encode_utf16().count(),
         split::LIMIT
      );
      preview.insert(&button(Hook::Stage, &label, ButtonStyle::Primary)?, None);
      if index > 0 {
         preview.insert(
            &button(Hook::Previous, "Previous", ButtonStyle::Secondary)?,
            None,
         );
      }
      if index + 1 < parts.len() {
         preview.insert(&button(Hook::Next, "Next", ButtonStyle::Secondary)?, None);
      }
      preview.insert(
         &Node::create(
            Hook::Dialog.into(),
            &Component::Text(Text {
               value: part.clone(),
               style: TextStyle::Code,
               color: None,
            }),
         )?,
         None,
      );
      self.clear();
      self.root.insert(&preview, None);
      self.preview = Some(preview);
      Ok(())
   }
}

impl Draft {
   fn current(&self, channel: Option<u64>) -> bool {
      channel == Some(self.channel)
         && current_user() == Some(self.user)
         && now().abs_diff(self.updated) < 600_000
   }

   fn event(&mut self, tag: Hook, event: Event) -> Result<(), String> {
      let View::Review(page) = &mut self.view else {
         return Ok(());
      };
      self.updated = now();
      match (tag, event) {
         (Hook::Draft, Event::Input(text)) if self.text != text => {
            self.text = text;
            self.parts.clear();
            self.index = 0;
            page.clear();
         },
         (Hook::Preview, Event::Press) => {
            let parts = split::split(&self.text)?;
            page.show(&parts, 0)?;
            self.parts = parts;
            self.index = 0;
         },
         (Hook::Previous, Event::Press) if self.index > 0 => {
            page.show(&self.parts, self.index - 1)?;
            self.index -= 1;
         },
         (Hook::Next, Event::Press) if self.index + 1 < self.parts.len() => {
            page.show(&self.parts, self.index + 1)?;
            self.index += 1;
         },
         (Hook::Stage, Event::Press) if page.preview.is_some() => {
            self.view = View::Staged;
            toast("Part staged. Press Split draft in an empty box and wait before typing.");
         },
         _ => {},
      }
      Ok(())
   }
}

fn check(channel: Option<u64>) -> bool {
   if DRAFT.with_borrow(|draft| draft.as_ref().is_some_and(|draft| !draft.current(channel))) {
      DRAFT.set(None);
      toast("Local draft expired or the account or channel changed.");
      return false;
   }
   true
}

async fn press(channel: Option<u64>) -> Result<(), String> {
   let channel = channel
      .filter(|&id| id != 0)
      .ok_or("Open a message box first.")?;
   let user = DRAFT
      .with_borrow(|draft| draft.as_ref().map(|draft| draft.user))
      .or_else(current_user)
      .filter(|&id| id != 0)
      .ok_or("Can't confirm the active account.")?;
   let staged = DRAFT.with_borrow(|draft| {
      let draft = draft
         .as_ref()
         .filter(|draft| matches!(draft.view, View::Staged))?;
      Some(format!(
         "Insert part {} of {}",
         draft.index + 1,
         draft.parts.len()
      ))
   });
   let press = PRESS.get().wrapping_add(1);
   PRESS.set(press);
   let insert = if let Some(label) = staged {
      let options = ["Review draft".to_owned(), label].map(|label| {
         Choice {
            label,
            icon: None,
            danger: false,
         }
      });
      let insert = match choose(Some("Split draft".to_owned()), None, options.into()).await {
         Some(0) => false,
         Some(1) => true,
         _ => return Ok(()),
      };
      if PRESS.get() != press || DRAFT.with_borrow(Option::is_none) || !check(Some(channel)) {
         return Ok(());
      }
      insert
   } else {
      false
   };
   if current_place().channel != Some(channel) {
      DRAFT.set(None);
      return Err("Open this channel on its own first.".to_owned());
   }
   if !composer_visible(channel) {
      return Err("Can't confirm the active message box.".to_owned());
   }
   let text = composer_text_in(channel).ok_or("Can't read this message box.")?;
   if current_user() != Some(user) {
      DRAFT.set(None);
      return Err("The active account changed.".to_owned());
   }
   DRAFT.with_borrow_mut(|pending| {
      if let Some(draft) = pending {
         if matches!(draft.view, View::Review(_)) {
            return Ok(());
         }
         draft.updated = now();
         draft.view = View::Retained;
         if insert && text.is_empty() {
            let part = draft
               .parts
               .get(draft.index)
               .ok_or("Preview the draft again.")?;
            if !insert_composer_in_if_empty(channel, part) {
               return Err("Couldn't confirm insertion. Check the box before retrying.".to_owned());
            }
            return Ok(());
         }
         if insert {
            toast("The message box isn't empty. Nothing inserted.");
         }
         let mut page = Page::open(&draft.text)?;
         page.show(&draft.parts, draft.index)?;
         draft.view = View::Review(page);
      } else {
         *pending = Some(Draft {
            id: press,
            user,
            channel,
            updated: now(),
            view: View::Review(Page::open(&text)?),
            text,
            parts: Vec::new(),
            index: 0,
         });
         defer(Hook::Dialog.into(), press);
      }
      Ok(())
   })
}

struct DraftSplitter;

#[sunbird_sdk::plugin(
   grants: [messages],
   tags: Hook,
   description: "Preview a long draft locally and insert one part at a time without sending it",
   version: "1.0.0",
   min_sunbird: "2026.12.30.1158",
   platform: ["android", "ios", "linux"],
   author: "hawkff",
   enabled: false,
)]
impl Plugin for DraftSplitter {
   async fn init() -> Result<(), String> {
      let button = button(Hook::Composer, "Split draft", ButtonStyle::Icon)?;
      let mounted = mount(Slot::ComposerActions.name(), &button)?;
      BUTTON.set(Some((button, mounted)));
      Ok(())
   }

   async fn account_switched(_user: u64) {
      DRAFT.set(None);
   }

   async fn deferred(_tag: Hook, id: u64) {
      loop {
         sleep(3000).await;
         if !DRAFT.with_borrow(|draft| draft.as_ref().is_some_and(|draft| draft.id == id)) {
            return;
         }
         if !check(current_place().channel) {
            return;
         }
      }
   }

   async fn ui_event(tag: Hook, event: Event, place: Place) {
      if !check(place.channel) {
         return;
      }
      if tag == Hook::Composer && matches!(event, Event::Press) {
         if let Err(message) = press(place.channel).await {
            toast(&message);
         }
         return;
      }
      DRAFT.with_borrow_mut(|draft| {
         let Some(open) = draft.as_mut() else {
            return;
         };
         if matches!(open.view, View::Review(_))
            && matches!(
               (tag, &event),
               (Hook::Dialog, Event::Dismissed) | (Hook::Discard, Event::Press)
            )
         {
            *draft = None;
         } else if let Err(message) = open.event(tag, event) {
            toast(&message);
         }
      });
   }
}
