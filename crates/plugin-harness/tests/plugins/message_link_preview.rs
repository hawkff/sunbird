use plugin_harness::{
   Api,
   Change,
   Event,
   Message,
   scenario,
};
use serde_json::json;

fn link(channel: u64) -> Message {
   Message::new(900)
      .in_channel(channel)
      .saying(&format!("https://discord.com/channels/@me/{channel}/800"))
}

scenario!(reads_only_the_requested_message_on_press, |app| {
   let server = app.server();
   let channel = server.channel().id();
   let source = Message::new(900)
      .in_server(server)
      .in_channel(channel)
      .saying(&format!(
         "https://discord.com/channels/{}/{channel}/800",
         server.id()
      ));
   let row = app.action();
   assert!(row.shown_on(&source));
   assert_eq!(app.raw_requests().len(), 0);
   let text = "界".repeat(321);
   app.reply_with(Api::Messages { channel }, 200, &[Message::new(800)
      .in_channel(channel)
      .saying(&text)]);
   row.press(&source);

   let requests = app.raw_requests();
   assert_eq!(requests.len(), 1);
   assert_eq!(requests[0].method, "GET");
   assert_eq!(requests[0].user, Some(app.me()));
   assert_eq!(
      requests[0].url,
      format!("/channels/{channel}/messages?around=800&limit=1")
   );
   let expected = format!("someone: {}…", "界".repeat(320));
   assert_eq!(app.page().texts(), [expected.as_str()]);
   assert_eq!(app.page().buttons().len(), 0);
   assert_eq!(app.copied().len(), 0);
   assert_eq!(app.composed().len(), 0);
   assert_eq!(app.opened().len(), 0);

   let guild = |id: u64| app.gateway_json(Event::GuildDelete, &format!(r#"{{"id":"{id}"}}"#));
   guild(server.id() + 1);
   assert!(app.has_page());
   guild(server.id());
   assert!(!app.has_page());
});

scenario!(rejects_disguised_or_ambiguous_links_even_on_press, |app| {
   let row = app.action();
   for text in [
      "https://discord.com.example/channels/@me/1/800",
      "https://discord.com@other.invalid/channels/@me/1/800",
      "http://discord.com/channels/@me/1/800",
      "https://discord.com/channels/@me/2/800",
      "https://discord.com/channels/@me/1/900",
      "https://discord.com/channels/@me/1/+800",
      "https://discord.com/channels/@me/1/0800",
      "https://discord.com/channels/@me/1/800?x=1",
      "https://discord.com/channels/@me/1/800/1",
      "||https://discord.com/channels/@me/1/800||",
      "<https://discord.com/channels/@me/1/800>",
      "see https://discord.com/channels/@me/1/800",
   ] {
      let source = Message::new(900).saying(text);
      assert!(!row.shown_on(&source));
      row.press(&source);
   }
   assert!(!row.shown_on(&link(1).suppressed()));
   assert!(!row.shown_on(&link(1).file("SPOILER_image.png")));
   assert!(!row.shown_on(&link(1).in_server(app.server())));
   let channel = app.server().channel().id();
   row.press(&link(channel));
   assert_eq!(app.raw_requests().len(), 0);
   assert!(!app.has_page());
});

scenario!(never_falls_back_to_cached_or_nearby_messages, |app| {
   let channel = app.dm().id();
   let source = link(channel);
   let row = app.action();
   let read = Api::Messages { channel };
   let target = Message::new(800).in_channel(channel).saying("cached");
   app.cache_message(&target);
   row.press(&source);
   assert!(!app.has_page());
   app.reply_with(read.clone(), 200, &json!({"error": true}));
   row.press(&source);
   assert!(!app.has_page());
   app.reply_with(read.clone(), 403, &[target]);
   row.press(&source);
   assert!(!app.has_page());
   for other in [
      Message::new(801).in_channel(channel),
      Message::new(800).in_channel(channel + 1),
      Message::new(800)
         .in_channel(channel)
         .in_server(app.server()),
   ] {
      app.reply_with(read.clone(), 200, &[other.saying("different")]);
      row.press(&source);
      assert!(!app.has_page());
   }
   assert_eq!(app.requests(), vec![read; 6]);
});

scenario!(withholds_sensitive_text_and_hidden_messages, |app| {
   let channel = app.dm().id();
   let source = link(channel);
   let read = Api::Messages { channel };
   for (flags, text) in [
      (0, "prefix ||spoiler||"),
      (0, "`code`"),
      (0, "E2E-key.example"),
      (0, "e2e.example"),
      (0, "Copy E2E-backup.example"),
      (0, "-----BEGIN PRIVATE KEY-----"),
      (0, "e2e. followed by e2e._token"),
      (4, "suppressed"),
      (64, "ephemeral"),
      (1 << 17, "hidden"),
   ] {
      app.reply_with(read.clone(), 200, &[json!({
         "id": "800", "channel_id": channel.to_string(), "flags": flags, "content": text,
         "author": {"id": "123", "username": "someone"}
      })]);
      app.action().press(&source);
      assert!(!app.has_page());
   }
   assert!(
      app.toasts()
         .iter()
         .all(|text| text == "Preview unavailable")
   );
});

scenario!(ordinary_e2e_prose_is_visible, |app| {
   let channel = app.dm().id();
   let text = "Run the e2e-tests. Next, try e2e.";
   app.reply_with(Api::Messages { channel }, 200, &[Message::new(800)
      .in_channel(channel)
      .saying(text)]);
   app.action().press(&link(channel));
   assert_eq!(app.page().texts(), [format!("someone: {text}")]);
});

scenario!(respects_blocks_and_ignores_on_both_sides, |app| {
   let channel = app.dm().id();
   let blocked = app.user();
   blocked.block();
   let ignored = app.user();
   ignored.ignore();
   let row = app.action();
   row.press(&link(channel).by(blocked.id()));
   assert_eq!(app.raw_requests().len(), 0);
   for user in [blocked, ignored] {
      let target = Message::new(800)
         .in_channel(channel)
         .by(user.id())
         .saying("hidden");
      app.reply_with(Api::Messages { channel }, 200, &[target]);
      row.press(&link(channel));
      assert!(!app.has_page());
   }
   assert_eq!(app.requests().len(), 2);
   let user = app.user().id();
   let target = Message::new(800)
      .in_channel(channel)
      .by(user)
      .saying("visible");
   app.reply_with(Api::Messages { channel }, 200, &[target]);
   row.press(&link(channel));
   assert!(app.has_page());
   let ignore = |id: u64| {
      app.gateway_json(
         Event::RelationshipUpdate,
         &format!(r#"{{"id":"{id}","type":0,"user_ignored":true}}"#),
      );
   };
   ignore(ignored.id());
   assert!(app.has_page());
   ignore(user);
   assert!(!app.has_page());

   row.press(&link(channel));
   assert!(app.has_page());
   app.change(Change::Blocked { user: ignored.id() });
   assert!(app.has_page());
   app.change(Change::Blocked { user });
   assert!(!app.has_page());
});

scenario!(drops_stale_replies_and_closes_the_viewer, |app| {
   let channel = app.dm().id();
   let source = link(channel);
   let target = Message::new(800).in_channel(channel).saying("text");
   app.reply_with(Api::Messages { channel }, 200, &[target]);
   let row = app.action();
   app.edit_before_reply(&format!(r#"{{"id":"900","channel_id":"{channel}"}}"#));
   row.press(&source);
   assert!(!app.has_page());

   row.press(&source);
   assert_eq!(app.page().texts(), ["someone: text"]);
   app.gateway_json(
      Event::MessageDeleteBulk,
      &format!(r#"{{"ids":["701"],"channel_id":"{channel}"}}"#),
   );
   assert!(app.has_page());
   app.change(Change::ChannelDeleted {
      channel: channel + 1,
   });
   assert!(app.has_page());
   app.change(Change::ChannelDeleted { channel });
   assert!(!app.has_page());
   row.press(&source);
   assert!(app.has_page());
   app.gateway(Event::MessageDelete, &source);
   assert!(!app.has_page());
   let next = Message::new(901)
      .in_channel(channel)
      .saying(&format!("https://discord.com/channels/@me/{channel}/800"));
   row.press(&next);
   assert!(app.has_page());
   app.accounts(app.me() + 2, true);
   app.wait_until("preview closed on account switch", |app| !app.has_page());
});
