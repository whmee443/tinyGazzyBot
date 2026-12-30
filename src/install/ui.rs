use std::io::{self, IsTerminal, Write};

use anyhow::{Result, ensure};
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEventKind,
        KeyModifiers,
    },
    execute, queue,
    style::{Color, Print, ResetColor, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};

#[derive(Clone, Copy)]
pub(super) enum Language {
    English,
    Russian,
}

impl Language {
    pub(super) fn pick(self, en: &'static str, ru: &'static str) -> &'static str {
        match self {
            Self::English => en,
            Self::Russian => ru,
        }
    }
}

pub(super) struct Setup {
    pub lang: Language,
    pub token: String,
    pub users: String,
    pub seconds: u64,
    pub threads: usize,
}

#[derive(Clone, Copy)]
enum Page {
    Language,
    Edit(usize),
    Review(bool),
}

struct Form {
    lang: Language,
    page: Page,
    preview: bool,
    fields: [String; 4],
    replace: bool,
    error: Option<&'static str>,
}

impl Form {
    fn new(preview: bool) -> Self {
        Self {
            lang: Language::English,
            page: Page::Language,
            preview,
            fields: [String::new(), String::new(), "600".into(), "1".into()],
            replace: true,
            error: None,
        }
    }

    fn focus(&mut self, page: Page) {
        self.page = page;
        self.error = None;
        self.replace = true;
    }

    fn input(&mut self, s: &str) {
        let Page::Edit(i) = self.page else { return };
        if (self.preview && i == 0) || s.is_empty() {
            return;
        }
        let valid = s.bytes().all(|c| match i {
            0 => c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b':'),
            1 => c.is_ascii_digit() || matches!(c, b',' | b' '),
            _ => c.is_ascii_digit(),
        });
        let field = &mut self.fields[i];
        let size = if self.replace { 0 } else { field.len() };
        if !valid || size + s.len() > [256, 4096, 8, 8][i] {
            self.error = Some(
                self.lang
                    .pick("Check format and length.", "Проверьте формат и длину."),
            );
            return;
        }
        if self.replace {
            field.clear();
        }
        field.push_str(s);
        self.replace = false;
        self.error = None;
    }

    fn advance(&mut self, i: usize) {
        // A rejected paste must not turn a private allowlist into public access.
        if self.error.is_some() {
            return;
        }
        let field = &self.fields[i];
        let invalid = match i {
            0 => {
                !self.preview
                    && (field.split_once(':').is_none_or(|(_, key)| key.len() < 30)
                        || crate::telegram::Api::new(field).is_err())
            }
            1 => !field.is_empty() && crate::bot::allowlist(Some(field)).is_err(),
            2 => !(1..=7200).contains(&field.parse::<u64>().unwrap_or_default()),
            _ => !(1..=16).contains(&field.parse::<usize>().unwrap_or_default()),
        };
        if invalid {
            self.replace = true;
            self.error = Some(self.lang.pick("Check this value.", "Проверьте значение."));
        } else if i == 3 {
            self.focus(Page::Review(false));
        } else {
            self.focus(Page::Edit(i + 1));
        }
    }

    fn finish(self) -> Result<Setup> {
        let [token, users, seconds, threads] = self.fields;
        Ok(Setup {
            lang: self.lang,
            token,
            users: users.replace(' ', ""),
            seconds: seconds.parse()?,
            threads: threads.parse()?,
        })
    }

    fn draw(&self, out: &mut impl Write) -> io::Result<bool> {
        let (cols, rows) = terminal::size()?;
        let width = usize::from(cols.saturating_sub(2).min(60));
        let left = (cols - width as u16) / 2;
        let mut y = rows.saturating_sub(15) / 2;
        let tr = |en, ru| self.lang.pick(en, ru);
        let mint = Color::AnsiValue(86);
        let white = Color::AnsiValue(255);
        let muted = Color::AnsiValue(146);
        let gold = Color::AnsiValue(222);
        queue!(
            out,
            SetBackgroundColor(Color::AnsiValue(233)),
            Clear(ClearType::All)
        )?;
        if width < 26 || rows < 15 {
            let msg: String = tr("Resize to 28×15", "Нужно 28×15")
                .chars()
                .take(width)
                .collect();
            execute!(out, MoveTo(0, 0), SetForegroundColor(white), Print(msg))?;
            return Ok(false);
        }
        let mut line = |color: Color, text: &str| -> io::Result<()> {
            queue!(out, MoveTo(left, y), SetForegroundColor(color), Print(text))?;
            y += 1;
            Ok(())
        };
        let badge = if self.preview { "  DEMO" } else { "" };
        line(mint, &format!("▂▅█▃▆▂  tinyGazzyBot{badge}"))?;
        line(muted, "Telegram TinyASR · INT4")?;
        let stage = match self.page {
            Page::Language => 1,
            Page::Edit(_) => 2,
            Page::Review(_) => 3,
        };
        let filled = width * stage / 3;
        line(
            mint,
            &format!("{}{}", "━".repeat(filled), "─".repeat(width - filled)),
        )?;
        line(muted, "")?;
        if let Page::Language = self.page {
            line(white, "01   Language / Язык")?;
            line(muted, "")?;
            let english = matches!(self.lang, Language::English);
            line(
                if english { mint } else { white },
                tr("❯  1   English", "   1   English"),
            )?;
            line(
                if english { white } else { mint },
                tr("   2   Русский", "❯  2   Русский"),
            )?;
            line(muted, "")?;
            line(muted, "↑↓   Enter OK   Esc ×")?;
            out.flush()?;
            return Ok(true);
        }
        let editing = match self.page {
            Page::Edit(i) => Some(i),
            _ => None,
        };
        line(
            white,
            if editing.is_some() {
                tr("02   Bot settings", "02   Настройки бота")
            } else {
                tr("03   Review", "03   Проверка")
            },
        )?;
        let token = if self.preview {
            "DEMO"
        } else if self.fields[0].is_empty() {
            "—"
        } else {
            "••••••••"
        };
        let ids = &self.fields[1];
        let users = if ids.is_empty() {
            tr("Everyone", "Для всех").to_owned()
        } else if ids.len() > width - 12 {
            format!("…{}", &ids[ids.len() - (width - 13)..])
        } else {
            ids.clone()
        };
        let fields = [
            (tr("Token", "Токен"), token.to_owned()),
            (tr("Users", "Доступ"), users),
            (
                tr("Audio", "Аудио"),
                format!("{} {}", self.fields[2], tr("s", "с")),
            ),
            ("CPU", self.fields[3].clone()),
        ];
        for (i, (name, value)) in fields.iter().enumerate() {
            let (mark, color) = if editing == Some(i) {
                ("❯", mint)
            } else if i == 1 && ids.is_empty() {
                (" ", gold)
            } else {
                (" ", white)
            };
            line(color, &format!("{mark}  {name:<9}{value}"))?;
        }
        line(muted, "")?;
        if let Page::Review(yes) = self.page {
            if self.preview {
                line(gold, tr("Demo only.", "Демонстрация."))?;
                line(gold, tr("No changes.", "Изменений не будет."))?;
            } else if width >= 46 {
                line(
                    gold,
                    tr(
                        "Install FFmpeg via apt if missing.",
                        "Установим FFmpeg через apt, если его нет.",
                    ),
                )?;
                line(
                    gold,
                    tr(
                        "Start via systemd now and on boot.",
                        "Запустим бота и включим автозапуск в systemd.",
                    ),
                )?;
            } else {
                line(
                    gold,
                    tr("apt if FFmpeg is missing", "Нет FFmpeg? Ставим с apt"),
                )?;
                line(
                    gold,
                    tr("systemd now and on boot", "systemd сразу и при старте"),
                )?;
            }
            let action = if self.preview {
                tr("Finish", "Готово")
            } else {
                tr("Install", "Установить")
            };
            let back = tr("Back", "Назад");
            line(
                mint,
                &if yes {
                    format!("  {back}   ❯ {action}")
                } else {
                    format!("❯ {back}     {action}")
                },
            )?;
            line(muted, "← →   Enter OK   Esc ×")?;
        } else if let Page::Edit(i) = self.page {
            let hint = match i {
                0 if self.preview => tr("Demo needs no token.", "Токен не нужен в демо."),
                0 => tr("Paste @BotFather token.", "Токен от @BotFather."),
                1 if width >= 54 => tr(
                    "Telegram IDs, comma-separated. Empty allows everyone.",
                    "ID Telegram через запятую. Пусто — доступ для всех.",
                ),
                1 => tr("IDs with commas or blank", "ID через запятую или пусто"),
                2 => tr("1–7200 seconds", "1–7200 секунд"),
                _ => tr("1–16 threads. VPS → 1", "1–16 потоков. VPS → 1"),
            };
            line(muted, hint)?;
            line(gold, self.error.unwrap_or(""))?;
            line(
                muted,
                tr("Ctrl+U clear   ↑↓ move", "Ctrl+U очистить   ↑↓ шаг"),
            )?;
            line(
                muted,
                tr("Enter next   Esc cancel", "Enter далее   Esc отмена"),
            )?;
        }
        out.flush()?;
        Ok(true)
    }
}

struct Terminal;

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            ResetColor,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub(super) fn wizard(preview: bool) -> Result<Option<Setup>> {
    use KeyCode::*;
    ensure!(
        io::stdin().is_terminal() && io::stdout().is_terminal(),
        "Run in an interactive terminal / Нужен терминал"
    );
    terminal::enable_raw_mode()?;
    let _guard = Terminal;
    let mut out = io::stdout().lock();
    execute!(out, EnterAlternateScreen, Hide, EnableBracketedPaste)?;
    let mut form = Form::new(preview);
    loop {
        let ready = form.draw(&mut out)?;
        let key = match event::read()? {
            Event::Paste(text) if ready => {
                form.input(text.trim());
                continue;
            }
            Event::Key(k) if k.kind != KeyEventKind::Release => k,
            _ => continue,
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if key.code == Esc || (ctrl && matches!(key.code, Char('c' | 'C'))) {
            return Ok(None);
        }
        if !ready {
            continue;
        }
        match (form.page, key.code) {
            (Page::Language, Up | Left | Char('1')) => form.lang = Language::English,
            (Page::Language, Down | Right | Char('2')) => form.lang = Language::Russian,
            (Page::Language, Enter | Tab) => form.focus(Page::Edit(0)),
            (Page::Edit(i), Enter | Tab | Down) => form.advance(i),
            (Page::Edit(0), Up | BackTab) => form.focus(Page::Language),
            (Page::Edit(i), Up | BackTab) => form.focus(Page::Edit(i - 1)),
            (Page::Edit(i), Backspace | Delete | Char('u' | 'U'))
                if key.code == Backspace || key.code == Delete || ctrl =>
            {
                if key.code == Backspace {
                    form.fields[i].pop();
                } else {
                    form.fields[i].clear();
                }
                form.replace = false;
                form.error = None;
            }
            (Page::Edit(_), Char(c)) if !ctrl => form.input(&c.to_string()),
            (Page::Review(_), Left | Up) => form.focus(Page::Review(false)),
            (Page::Review(_), Right | Down) => form.focus(Page::Review(true)),
            (Page::Review(true), Enter) => return form.finish().map(Some),
            (Page::Review(_), Backspace | BackTab | Enter) => form.focus(Page::Edit(3)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_ignores_token_and_requires_confirmation() -> Result<()> {
        let mut form = Form::new(true);
        form.focus(Page::Edit(0));
        form.input("ignored");
        for i in 0..4 {
            form.advance(i);
        }
        assert!(matches!(form.page, Page::Review(false)));
        let setup = form.finish()?;
        assert!(setup.token.is_empty() && setup.users.is_empty());
        assert_eq!((setup.seconds, setup.threads), (600, 1));
        Ok(())
    }

    #[test]
    fn rejects_bad_values_before_review() -> Result<()> {
        let mut form = Form::new(false);
        for (i, value) in ["bad", "group", "7201", "0"].into_iter().enumerate() {
            form.focus(Page::Edit(i));
            form.input(value);
            form.advance(i);
            assert!(form.error.is_some());
        }
        let mut form = Form::new(true);
        form.focus(Page::Edit(1));
        for (i, value) in ["123, 456", "60", "2"].into_iter().enumerate() {
            form.input(value);
            form.advance(i + 1);
        }
        assert!(matches!(form.page, Page::Review(false)));
        let setup = form.finish()?;
        assert_eq!(
            (setup.users.as_str(), setup.seconds, setup.threads),
            ("123,456", 60, 2)
        );
        Ok(())
    }
}
