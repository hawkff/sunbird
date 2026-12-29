pub const LIMIT: usize = 2000;

const UNSAFE_BREAK: &str =
   "Can't split safely. Check long links, spoilers, whitespace and code spans or fences.";

#[derive(Clone, Copy)]
struct Cut<'a> {
   end:   usize,
   fence: &'a str,
}

impl Cut<'_> {
   fn closing(self, text: &str) -> &'static str {
      if self.fence.is_empty() {
         ""
      } else if text[..self.end].ends_with('\n') {
         "```"
      } else {
         "\n```"
      }
   }
}

// A continuation repeats the original opening line, including its language and
// line ending.
fn next<'a>(text: &'a str, mut fence: &'a str) -> Result<Cut<'a>, &'static str> {
   let mut used = fence.encode_utf16().count();
   let mut end = 0;
   let mut spoiler = false;
   let mut inline = 0;
   let mut newline = None;
   let mut space = None;
   let mut hard = None;
   let mut content = false;
   let last = text.trim_end().len();
   'lines: for line in text.split_inclusive('\n') {
      if let Some(language) = line.trim().strip_prefix("```") {
         if spoiler
            || inline != 0
            || language.contains('`')
            || (!fence.is_empty() && !language.is_empty())
         {
            return Err(UNSAFE_BREAK);
         }
         used += line.encode_utf16().count();
         end += line.len();
         if used > LIMIT {
            break;
         }
         if fence.is_empty() {
            fence = line;
         } else {
            fence = "";
            newline = Some(Cut { end, fence });
         }
         continue;
      }
      if line.contains("```") {
         return Err(UNSAFE_BREAK);
      }
      for word in line.split_inclusive([' ', '\t', '\n']) {
         // Keep link and mention tokens whole even when they exceed the entire
         // budget.
         let protected = word.contains(['.', ':', '/', '<', '>', '@', '|', '`']);
         let word_end = end + word.trim_end().len();
         if fence.is_empty() && word.contains('`') {
            if word.contains("\\`") || word.contains("||") {
               return Err(UNSAFE_BREAK);
            }
            // Single and double backticks can each enclose spaces and mentions.
            for run in word.split(|ch| ch != '`').filter(|run| !run.is_empty()) {
               if inline == 0 {
                  inline = run.len();
               } else if inline == run.len() {
                  inline = 0;
               }
            }
         } else if fence.is_empty() && inline == 0 {
            if word.contains("\\|") || word.contains("|||") {
               return Err(UNSAFE_BREAK);
            }
            spoiler ^= word.matches("||").count() % 2 == 1;
         }
         for ch in word.chars() {
            used += ch.len_utf16();
            end += ch.len_utf8();
            let cut = Cut { end, fence };
            if used + cut.closing(text).len() > LIMIT {
               break 'lines;
            }
            content |= !ch.is_whitespace();
            if !content || spoiler || inline != 0 || end >= last {
               continue;
            }
            if ch == '\n' {
               newline = Some(cut);
            } else if matches!(ch, ' ' | '\t') || end == word_end {
               space = Some(cut);
            } else if !protected && !matches!(ch, '\r' | '\u{200d}') {
               hard = Some(cut);
            }
         }
      }
   }
   if end == text.len() && used <= LIMIT {
      if spoiler || inline != 0 || !fence.is_empty() {
         return Err(UNSAFE_BREAK);
      }
      return Ok(Cut { end, fence });
   }
   let cut = newline.or(space).or(hard).ok_or(UNSAFE_BREAK)?;
   // Refuse ambiguous breaks before common combining marks and emoji
   // continuations.
   if matches!(
      text[cut.end..].chars().next(),
      Some(
         '\u{300}'..='\u{36f}' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}' | '\u{1f3fb}'..='\u{1f3ff}',
      )
   ) {
      return Err(UNSAFE_BREAK);
   }
   Ok(cut)
}

pub fn split(mut text: &str) -> Result<Vec<String>, &'static str> {
   if text.len() > 32 * 1024 {
      return Err("Draft exceeds 32 KiB. Shorten it before previewing.");
   }
   if text.trim().is_empty() {
      return Err("Type or paste a draft first.");
   }
   if text.encode_utf16().count() <= LIMIT {
      return Ok(vec![text.to_owned()]);
   }
   let mut parts = Vec::new();
   let mut opening = "";
   while !text.is_empty() {
      let cut = next(text, opening)?;
      let (body, rest) = text.split_at(cut.end);
      if body.trim().is_empty() || parts.len() >= 64 {
         return Err(UNSAFE_BREAK);
      }
      parts.push(format!("{opening}{body}{}", cut.closing(text)));
      text = rest;
      opening = cut.fence;
   }
   Ok(parts)
}
