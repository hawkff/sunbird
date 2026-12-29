use phoenix_runtime::MountSlot;
use plugin_harness::{
   App,
   scenario,
};

fn stage(app: &App) {
   app.button(MountSlot::ComposerActions).press();
   app.page().type_text(0, "part");
   app.page().press(0);
   app.page().press(2);
}

scenario!(reviews_a_paste_and_inserts_only_the_selected_part, |app| {
   let channel = app.dm().open();
   let button = app.button(MountSlot::ComposerActions);
   button.press();
   assert_eq!(app.page().title(), "Split draft");
   let first = format!("{}\n", "x".repeat(1998));
   let last = "  <@42> ||two words|| https://example.org/  ";
   app.page().type_text(0, &format!("{first}{last}"));
   app.page().press(0);
   assert_eq!(app.page().texts(), [first.as_str()]);
   assert_eq!(app.page().buttons()[2], "Stage part 1 of 2 (1999/2000)");
   app.page().press(3);
   assert_eq!(app.page().texts(), [last]);
   app.page().press(2);
   assert_eq!(app.composed().len(), 0);
   app.pick(1);
   button.press();
   app.wait_until("inserting part two", |app| !app.composed().is_empty());
   assert_eq!(channel.draft().as_deref(), Some(last));

   button.press();
   assert_eq!(app.page().texts(), [last]);
   app.page().press(3);
   assert_eq!(app.page().texts(), [first.as_str()]);
   app.page().press(1);
   assert_eq!(app.composed(), [last]);
   assert_eq!(app.requests().len(), 0);
   assert_eq!(app.fetched().len(), 0);
   assert_eq!(app.copied().len(), 0);
   assert!(app.added().is_none());
});

scenario!(counts_utf16_and_invalidates_the_preview_on_edit, |app| {
   let channel = app.dm().open();
   let original = format!("{}\u{1f600}", "a".repeat(1998));
   app.type_message(&original);
   let button = app.button(MountSlot::ComposerActions);
   button.press();
   app.page().press(0);
   assert_eq!(app.page().buttons()[2], "Stage part 1 of 1 (2000/2000)");
   let prefix = "b".repeat(1999);
   app.page().type_text(0, &format!("{prefix}\u{1f600}"));
   assert_eq!(app.page().buttons(), [
      "Preview parts",
      "Discard local draft"
   ]);
   app.page().press(0);
   assert_eq!(app.page().texts(), [prefix.as_str()]);
   app.page().press(3);
   assert_eq!(app.page().texts(), ["\u{1f600}"]);
   app.page().press(1);
   button.press();
   app.page().press(0);
   assert_eq!(app.page().texts(), [original.as_str()]);
   assert_eq!(channel.draft(), Some(original));
   assert_eq!(app.composed().len(), 0);
});

scenario!(breaks_before_a_spoiler_not_at_a_space_inside_it, |app| {
   let _channel = app.dm().open();
   let prefix = "x ".repeat(998);
   app.type_message(&format!("{prefix}||a b||"));
   app.button(MountSlot::ComposerActions).press();
   app.page().press(0);
   assert_eq!(app.page().texts(), [prefix.as_str()]);
   app.page().press(3);
   assert_eq!(app.page().texts(), ["||a b||"]);
});

scenario!(keeps_mentions_inside_inline_code, |app| {
   let _channel = app.dm().open();
   app.button(MountSlot::ComposerActions).press();
   let prefix = "x ".repeat(997);
   for code in ["`abc @everyone`", "``abc ` @everyone``"] {
      app.page().type_text(0, &format!("{prefix}{code}"));
      app.page().press(0);
      assert_eq!(app.page().texts(), [prefix.as_str()]);
      app.page().press(3);
      assert_eq!(app.page().texts(), [code]);
   }
});

scenario!(budgets_both_fences_for_a_long_code_line, |app| {
   let _channel = app.dm().open();
   let line = "c".repeat(1990);
   app.type_message(&format!("```rs\n{line}d\n```"));
   app.button(MountSlot::ComposerActions).press();
   app.page().press(0);
   assert_eq!(app.page().texts(), [format!("```rs\n{line}\n```")]);
   app.page().press(3);
   assert_eq!(app.page().texts(), ["```rs\nd\n```"]);
});

scenario!(a_bad_later_part_keeps_the_whole_draft_in_review, |app| {
   let _channel = app.dm().open();
   app.button(MountSlot::ComposerActions).press();
   for text in [
      "  \n".to_owned(),
      format!("x\nhttps://example.org/{}", "a".repeat(2000)),
      format!("x\n||{}||", "a ".repeat(1000)),
      "a".repeat(32 * 1024 + 1),
   ] {
      app.page().type_text(0, &text);
      app.page().press(0);
      assert_eq!(app.page().buttons(), [
         "Preview parts",
         "Discard local draft"
      ]);
   }
   assert_eq!(app.toasts().len(), 4);
   assert_eq!(app.composed().len(), 0);
});

scenario!(dismissing_the_chooser_keeps_the_draft_closed, |app| {
   let _channel = app.dm().open();
   stage(app);
   let button = app.button(MountSlot::ComposerActions);
   button.press();
   app.wait_until("showing the chooser", |app| app.pickers() == 1);
   assert_eq!(app.draft_reads(), 1);
   assert_eq!(app.composed().len(), 0);
   button.press();
   app.wait_until("offering the staged part again", |app| app.pickers() == 2);
});

scenario!(refuses_a_nonempty_box_and_keeps_the_local_copy, |app| {
   let channel = app.dm().open();
   stage(app);
   app.type_message(" ");
   app.pick(1);
   app.button(MountSlot::ComposerActions).press();
   app.wait_until("refusing to append", |app| app.toasts().len() == 2);
   assert_eq!(channel.draft().as_deref(), Some(" "));
   assert_eq!(app.page().texts(), ["part"]);
   assert_eq!(app.composed().len(), 0);
});

scenario!(
   requires_a_visible_box_in_the_same_channel_and_account,
   |app| {
      let channel = app.dm().open();
      stage(app);
      let other = app.dm().open();
      app.button(MountSlot::ComposerActions).press();
      assert_eq!(other.draft().as_deref(), Some(""));
      let _open = channel.open();
      stage(app);
      app.accounts(42, true);
      app.button(MountSlot::ComposerActions).press();
      assert_eq!(app.pickers(), 0);
      assert_eq!(app.composed().len(), 0);
   }
);

scenario!(visibility_is_checked_again_after_confirmation, |app| {
   let _channel = app.dm().open();
   stage(app);
   app.miss_composer_check();
   app.pick(1);
   app.button(MountSlot::ComposerActions).press();
   app.wait_until("refusing a hidden box", |app| app.toasts().len() == 2);
   assert_eq!(app.composed().len(), 0);
   app.restart();
   app.button(MountSlot::ComposerActions).press();
   assert_eq!(app.page().buttons(), [
      "Preview parts",
      "Discard local draft"
   ]);
});
