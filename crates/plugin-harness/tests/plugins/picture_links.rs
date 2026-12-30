use plugin_harness::{
   App,
   Message,
   scenario,
};

const AVATAR: &str = "0123456789abcdef0123456789abcdef";
const BANNER: &str = "a_abcdef0123456789abcdef0123456789";
const ICON: &str = "11112222333344445555666677778888";

fn shown(app: &App, title: &str, path: &str) {
   let url = format!("https://cdn.discordapp.com/{path}?size=2048");
   if app.host().desktop() {
      assert_eq!(app.viewer_image(), Some(url));
      assert!(!app.has_page());
   } else {
      let page = app.page();
      assert_eq!(page.title(), title);
      assert_eq!(page.images(), [url]);
      assert!(app.viewer_image().is_none());
   }
   assert_eq!(app.opened().len(), 0);
   assert_eq!(app.raw_requests().len(), 0);
}

scenario!(picks_a_cached_picture_from_the_message_menu, |app| {
   let user = app.user();
   user.avatar(AVATAR);
   user.banner(BANNER);
   let server = app.server();
   server.icon(ICON);
   let message = Message::new(900).by(user.id()).in_server(server);
   let row = app.action();
   assert_eq!(row.label(), "View profile or server picture");
   assert!(row.shown_on(&message));
   assert!(!row.shown_on(&Message::new(901).by(0)));
   assert!(!app.has_page());
   assert!(app.viewer_image().is_none());

   row.press(&message);
   let choices = app.page();
   assert_eq!(choices.buttons(), [
      "Author avatar",
      "Profile banner",
      "Server icon"
   ]);
   assert_eq!(choices.images().len(), 0);
   assert_eq!(app.pickers(), 0);
   choices.press(0);
   shown(
      app,
      "Author avatar",
      &format!("avatars/{}/{AVATAR}.png", user.id()),
   );
   row.press(&message);
   app.page().press(1);
   shown(
      app,
      "Profile banner",
      &format!("banners/{}/{BANNER}.gif", user.id()),
   );
   row.press(&message);
   app.page().press(2);
   shown(
      app,
      "Server icon",
      &format!("icons/{}/{ICON}.png", server.id()),
   );
});

scenario!(uses_the_avatar_on_a_dm_when_the_user_is_not_cached, |app| {
   app.action()
      .press(&Message::new(900).by(42).with_avatar(AVATAR));
   assert_eq!(app.pickers(), 0);
   shown(app, "Author avatar", &format!("avatars/42/{AVATAR}.png"));
});

scenario!(
   uses_the_message_avatar_when_the_cached_hash_is_invalid,
   |app| {
      let user = app.user();
      user.avatar("a_1234");
      app.action()
         .press(&Message::new(900).by(user.id()).with_avatar(AVATAR));
      shown(
         app,
         "Author avatar",
         &format!("avatars/{}/{AVATAR}.png", user.id()),
      );
   }
);

scenario!(
   finds_the_server_of_a_history_message_without_a_guild_id,
   |app| {
      let server = app.server();
      server.icon(ICON);
      let channel = server.channel();
      app.action()
         .press(&Message::new(900).in_channel(channel.id()));
      assert_eq!(app.pickers(), 0);
      shown(
         app,
         "Server icon",
         &format!("icons/{}/{ICON}.png", server.id()),
      );
   }
);

scenario!(turning_off_closes_the_picture_choices, |app| {
   let user = app.user();
   user.avatar(AVATAR);
   user.banner(BANNER);
   app.action().press(&Message::new(900).by(user.id()));
   assert!(app.has_page());
   app.turn(false);
   assert!(!app.has_page());
   assert!(app.viewer_image().is_none());
});

scenario!(discards_a_choice_after_an_account_switch, |app| {
   let user = app.user();
   user.avatar(AVATAR);
   user.banner(BANNER);
   app.action().press(&Message::new(900).by(user.id()));
   let choices = app.page();
   app.accounts(app.me() + 1, true);
   choices.press(1);
   assert!(!app.has_page());
   assert!(app.viewer_image().is_none());
});

scenario!(ignores_invalid_hashes_and_message_links, |app| {
   let user = app.user();
   user.avatar("0123456789abcdef/123456789abcdef");
   user.banner("a_1234");
   let server = app.server();
   server.icon("https://example.invalid/icon.png");
   let message = Message::new(900)
      .by(user.id())
      .with_avatar("a_0123456789abcdef/123456789abcdef")
      .in_server(server)
      .saying("https://cdn.discordapp.com/avatars/1/0123456789abcdef0123456789abcdef.png");
   app.action().press(&message);
   assert_eq!(app.toasts(), ["No pictures cached for this message"]);
   assert_eq!(app.pickers(), 0);
   assert!(!app.has_page());
   assert!(app.viewer_image().is_none());
   assert_eq!(app.opened().len(), 0);
   assert_eq!(app.raw_requests().len(), 0);
});

scenario!(refuses_a_cache_from_another_account, |app| {
   let user = app.user();
   user.avatar(AVATAR);
   app.accounts(app.me() + 1, true);
   app.action().press(&Message::new(900).by(user.id()));
   assert_eq!(app.toasts(), ["No picture cache for this account"]);
   assert!(!app.has_page());
   assert!(app.viewer_image().is_none());
});
