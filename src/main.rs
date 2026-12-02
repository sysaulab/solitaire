use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, MouseButton,
        MouseEvent, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use rand::{seq::SliceRandom, Rng};
use ratatui::{
    backend::CrosstermBackend,
    buffer::Buffer,
    layout::{Constraint, Direction, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
    Frame, Terminal,
};
use std::{
    f64::consts::TAU,
    io,
    time::{Duration, Instant},
};
//use std::time::{Duration, Instant};


const PALETTE: &[Color] = &[
    Color::LightRed,
    Color::LightYellow,
    Color::LightGreen,
    Color::LightCyan,
    Color::LightBlue,
    Color::LightMagenta,
    Color::White,
];

const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(400);


// --- Pond Background ---
//
// A slow, ambient back-drop: a sparse grey starfield over a nearly-black sky,
// with a horizon at HORIZON_RATIO (2/3 down). Below the horizon is a pulsing
// deep-to-mid blue water surface whose glyphs drift with two slow sine swells.
// Formula-driven (no per-particle state) so it stays cheap and frame-rate
// independent.
//
// NOTE: answer #2 said "water fills the bottom half"; answer #1 said "water
// lower 1/3". We honour #1 (horizon at 2/3). Change HORIZON_RATIO to taste.
const HORIZON_RATIO: f64 = 3.0 / 4.0;
const SKY_BG: (u8, u8, u8) = (4, 6, 16);
const WATER_DEEP: (u8, u8, u8) = (8, 14, 32);
const WATER_MID: (u8, u8, u8) = (22, 44, 86);
const WATER_CREST: (u8, u8, u8) = (56, 100, 158);

fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f64) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::Rgb(
        (a.0 as f64 + (b.0 as f64 - a.0 as f64) * t) as u8,
        (a.1 as f64 + (b.1 as f64 - a.1 as f64) * t) as u8,
        (a.2 as f64 + (b.2 as f64 - a.2 as f64) * t) as u8,
    )
}

fn detect_truecolor() -> bool {
    // Degrade to colourless only on clear evidence of a non-colour terminal.
    // Modern emulators approximate Rgb() even in 256-colour mode, so we
    // default to colour.
    if std::env::var_os("NO_COLOR").is_some() {
        return false;
    }
    let term = std::env::var("TERM").unwrap_or_default();
    !(term.is_empty() || term == "dumb")
}

#[derive(Clone, Copy)]
struct Star {
    nx: f64,   // 0..1 across width
    ny: f64,   // 0..1 across sky (top of screen down to horizon)
    base: f64, // 0..1 intrinsic brightness
    phase: f64,
    speed: f64, // twinkle angular speed (rad/s)
}

struct Pond {
    stars: Vec<Star>,
    time: f64,
    truecolor: bool,
    last_dims: (u16, u16),
}

impl Pond {
    fn new() -> Self {
        Self {
            stars: Vec::new(),
            time: 0.0,
            truecolor: detect_truecolor(),
            last_dims: (0, 0),
        }
    }

    fn update(&mut self, dt: f64) {
        self.time += dt;
    }

    fn ensure_stars(&mut self, area: Rect) {
        if self.last_dims == (area.width, area.height) && !self.stars.is_empty() {
            return;
        }
        self.last_dims = (area.width, area.height);
        let horizon_y = area.y + (area.height as f64 * HORIZON_RATIO) as u16;
        let star_rows = horizon_y.saturating_sub(area.y);
        if area.width == 0 || star_rows == 0 {
            self.stars.clear();
            return;
        }
        // Sparse: one star per ~70 cells of sky.
        let cells = area.width as u32 * star_rows as u32;
        let count = ((cells / 70) as usize).clamp(6, 300);
        let mut rng = rand::thread_rng();
        self.stars.clear();
        self.stars.reserve(count);
        for _ in 0..count {
            self.stars.push(Star {
                nx: rng.gen_range(0.0..1.0),
                ny: rng.gen_range(0.0..1.0),
                base: rng.gen_range(0.15_f64..1.0).powf(0.7),
                phase: rng.gen_range(0.0..TAU),
                speed: rng.gen_range(0.12..0.32),
            });
        }
    }

    fn render(&mut self, buf: &mut Buffer, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        self.ensure_stars(area);

        let horizon_y = (area.y + (area.height as f64 * HORIZON_RATIO) as u16).min(area.bottom());

        // Sky
        let sky_style = if self.truecolor {
            Style::default().bg(Color::Rgb(SKY_BG.0, SKY_BG.1, SKY_BG.2))
        } else {
            Style::default()
        };
        for y in area.y..horizon_y {
            for x in area.x..area.right() {
                buf[(x, y)].set_symbol(" ").set_style(sky_style);
            }
        }

        // Water
        let t = self.time;
        let water_h = area.bottom().saturating_sub(horizon_y).max(1) as f64;
        for y in horizon_y..area.bottom() {
            let v = (y - horizon_y) as f64;
            let depth = (v / water_h).clamp(0.0, 1.0);
            let shade = 0.5 + 0.5 * depth; // dimmer near horizon, richer at bottom
            for x in area.x..area.right() {
                let u = x as f64;
                let a = (u * 0.173 + t * 0.30).sin();
                let b = (u * 0.087 + v * 0.55 - t * 0.21).sin();
                let c = (v * 0.311 + t * 0.13).sin();
                let wave = (((a * 0.5 + b * 0.35 + c * 0.15) + 1.0) * 0.5) * shade;

                let (sym, style) = if self.truecolor {
                    let bg = lerp_rgb(WATER_DEEP, WATER_MID, wave);
                    let fg = lerp_rgb(WATER_MID, WATER_CREST, wave);
                    let glyph = if wave < 0.40 {
                        " "
                    } else if wave < 0.50 {
                        "·"
                    } else if wave < 0.68 {
                        "~"
                    } else if wave < 0.84 {
                        "≈"
                    } else {
                        "≈"
                    };
                    (glyph, Style::default().fg(fg).bg(bg))
                } else {
                    let glyph = if wave < 0.42 {
                        " "
                    } else if wave < 0.62 {
                        "·"
                    } else if wave < 0.80 {
                        "~"
                    } else {
                        "≈"
                    };
                    (glyph, Style::default())
                };
                buf[(x, y)].set_symbol(sym).set_style(style);
            }
        }

        // Stars
        let star_span = horizon_y.saturating_sub(area.y);
        if star_span == 0 {
            return;
        }
        for s in &self.stars {
            let cx = area.x + (s.nx * area.width as f64) as u16;
            let cy = area.y + (s.ny * star_span as f64) as u16;
            if cx >= area.right() || cy >= horizon_y {
                continue;
            }
            let twinkle = (t * s.speed + s.phase).sin();
            let brightness = (s.base * (0.55 + 0.45 * twinkle)).clamp(0.0, 1.0);
            if brightness < 0.15 {
                continue;
            }
            let glyph = if brightness > 0.62 { "." } else { "·" };
            let style = if self.truecolor {
                let g = (50.0 + brightness * 180.0) as u8;
                Style::default().fg(Color::Rgb(g, g, g))
            } else {
                Style::default()
            };
            buf[(cx, cy)].set_symbol(glyph).set_style(style);
        }
    }
}



struct SolitaireState {
    stock: Vec<Card>,
    waste: Vec<Card>,
    foundations: [Vec<Card>; 4],
    tableau: [Vec<Card>; 7],
    drag: Option<DragState>,
    hit_regions: Vec<HitRegion>,
    moves: u32,
    last_click: Option<(Instant, PileId, Option<usize>, Position)>,
}





// --- Terminal Guard ---

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        execute!(io::stdout(), EnterAlternateScreen, EnableMouseCapture)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
    }
}

// --- Card & Solitaire Domain ---

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Suit {
    Hearts,
    Diamonds,
    Clubs,
    Spades,
}

impl Suit {
    const ALL: [Suit; 4] = [Suit::Hearts, Suit::Diamonds, Suit::Clubs, Suit::Spades];

    fn is_red(self) -> bool {
        matches!(self, Suit::Hearts | Suit::Diamonds)
    }

    fn symbol(self) -> &'static str {
        match self {
            Suit::Hearts => "♥",
            Suit::Diamonds => "♦",
            Suit::Clubs => "♣",
            Suit::Spades => "♠",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Card {
    suit: Suit,
    rank: u8, // 1 = Ace .. 13 = King
    face_up: bool,
}

impl Card {
    fn rank_str(self) -> &'static str {
        match self.rank {
            1 => "A",
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            6 => "6",
            7 => "7",
            8 => "8",
            9 => "9",
            10 => "10",
            11 => "J",
            12 => "Q",
            13 => "K",
            _ => "?",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PileId {
    Stock,
    Waste,
    Foundation(usize),
    Tableau(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GameMode {
    Playing,
    Victory,
}

#[derive(Debug, Clone)]
struct DragState {
    origin: PileId,
    cards: Vec<Card>,
    cursor_col: u16,
    cursor_row: u16,
    grab_offset_x: u16,
    grab_offset_y: u16,
}

#[derive(Debug, Clone, Copy)]
struct HitRegion {
    rect: Rect,
    pile: PileId,
    card_index: Option<usize>,
}

impl SolitaireState {
    fn new_deal() -> Self {
        let mut deck = Vec::with_capacity(52);
        for suit in Suit::ALL {
            for rank in 1..=13 {
                deck.push(Card {
                    suit,
                    rank,
                    face_up: false,
                });
            }
        }
        let mut rng = rand::thread_rng();
        deck.shuffle(&mut rng);

        let mut tableau: [Vec<Card>; 7] = Default::default();
        for (col_idx, col) in tableau.iter_mut().enumerate() {
            for row_idx in 0..=col_idx {
                let mut card = deck.pop().unwrap();
                card.face_up = row_idx == col_idx;
                col.push(card);
            }
        }

        Self {
            stock: deck,
            waste: Vec::new(),
            foundations: Default::default(),
            tableau,
            drag: None,
            hit_regions: Vec::new(),
            moves: 0,
            last_click: None,
        }
    }

    fn can_drop(&self, moving: &[Card], target: PileId) -> bool {
        let Some(&lead) = moving.first() else {
            return false;
        };

        match target {
            PileId::Stock | PileId::Waste => false,
            PileId::Foundation(idx) => {
                if moving.len() != 1 {
                    return false;
                }
                match self.foundations[idx].last() {
                    None => lead.rank == 1,
                    Some(top) => top.suit == lead.suit && lead.rank == top.rank + 1,
                }
            }
            PileId::Tableau(idx) => match self.tableau[idx].last() {
                None => lead.rank == 13,
                Some(top) => {
                    top.face_up
                        && top.suit.is_red() != lead.suit.is_red()
                        && top.rank == lead.rank + 1
                }
            },
        }
    }

    fn try_auto_move_to_foundation(&mut self, card: Card, origin: PileId) -> bool {
        for f_idx in 0..4 {
            let target = PileId::Foundation(f_idx);
            if self.can_drop(&[card], target) {
                self.place_cards(target, vec![card]);
                self.reveal_exposed_tableau_tops();
                self.moves += 1;
                return true;
            }
        }

        // Not eligible for any foundation right now; put it back cleanly
        self.place_cards(origin, vec![card]);
        false
    }

    fn draw_from_stock(&mut self) {
        if let Some(mut card) = self.stock.pop() {
            card.face_up = true;
            self.waste.push(card);
            self.moves += 1;
        } else if !self.waste.is_empty() {
            while let Some(mut card) = self.waste.pop() {
                card.face_up = false;
                self.stock.push(card);
            }
            self.moves += 1;
        }
    }

    fn reveal_exposed_tableau_tops(&mut self) {
        for col in &mut self.tableau {
            if let Some(top) = col.last_mut() {
                top.face_up = true;
            }
        }
    }

    fn is_won(&self) -> bool {
        self.foundations.iter().all(|f| f.len() == 13)
    }

    fn start_drag(
        &mut self,
        origin: PileId,
        cards: Vec<Card>,
        card_rect: Rect,
        cursor: Position,
    ) {
        self.drag = Some(DragState {
            origin,
            cards,
            cursor_col: cursor.x,
            cursor_row: cursor.y,
            grab_offset_x: cursor.x.saturating_sub(card_rect.x),
            grab_offset_y: cursor.y.saturating_sub(card_rect.y),
        });
    }

    fn place_cards(&mut self, pile: PileId, mut cards: Vec<Card>) {
        match pile {
            PileId::Waste => self.waste.append(&mut cards),
            PileId::Foundation(idx) => self.foundations[idx].append(&mut cards),
            PileId::Tableau(idx) => self.tableau[idx].append(&mut cards),
            PileId::Stock => {}
        }
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) -> bool {
        let pos = Position::new(mouse.column, mouse.row);

        match mouse.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(drag) = &mut self.drag {
                    drag.cursor_col = mouse.column;
                    drag.cursor_row = mouse.row;
                }
                false
            }

            MouseEventKind::Up(MouseButton::Left) => {
                let Some(drag) = self.drag.take() else {
                    return false;
                };

                let target = self
                    .hit_regions
                    .iter()
                    .rev()
                    .find(|r| r.rect.contains(pos))
                    .map(|r| r.pile);

                if let Some(target_pile) = target {
                    if target_pile != drag.origin && self.can_drop(&drag.cards, target_pile) {
                        self.place_cards(target_pile, drag.cards);
                        self.reveal_exposed_tableau_tops();
                        self.moves += 1;
                        return self.is_won();
                    }
                }

                self.place_cards(drag.origin, drag.cards);
                false
            }
MouseEventKind::Down(MouseButton::Left) => {
                let Some(&hit) = self
                    .hit_regions
                    .iter()
                    .rev()
                    .find(|r| r.rect.contains(pos))
                else {
                    self.last_click = None;
                    return false;
                };

                let now = Instant::now();
                let is_double_click = self.last_click.is_some_and(
                    |(prev_time, prev_pile, prev_idx, prev_pos)| {
                        now.duration_since(prev_time) <= DOUBLE_CLICK_WINDOW
                            && prev_pile == hit.pile
                            && prev_idx == hit.card_index
                            && prev_pos.x.abs_diff(pos.x) <= 1
                            && prev_pos.y.abs_diff(pos.y) <= 1
                    },
                );

                // Record this click before handling so rapid clicks still update timing
                self.last_click = Some((now, hit.pile, hit.card_index, pos));

                if is_double_click {
                    // If an earlier drag from this click is still active, reclaim its cards
                    if let Some(drag) = self.drag.take() {
                        if drag.origin == hit.pile && drag.cards.len() == 1 {
                            let card = drag.cards[0];
                            if self.try_auto_move_to_foundation(card, drag.origin) {
                                self.last_click = None;
                                return self.is_won();
                            }
                            return false;
                        } else {
                            self.place_cards(drag.origin, drag.cards);
                        }
                    }

                    match (hit.pile, hit.card_index) {
                        (PileId::Waste, Some(idx)) if idx + 1 == self.waste.len() => {
                            let card = self.waste.pop().unwrap();
                            if self.try_auto_move_to_foundation(card, PileId::Waste) {
                                self.last_click = None;
                                return self.is_won();
                            }
                        }
                        (PileId::Tableau(t), Some(idx))
                            if idx + 1 == self.tableau[t].len() && self.tableau[t][idx].face_up =>
                        {
                            let card = self.tableau[t].pop().unwrap();
                            if self.try_auto_move_to_foundation(card, PileId::Tableau(t)) {
                                self.last_click = None;
                                return self.is_won();
                            }
                        }
                        _ => {}
                    }
                    return false;
                }

                match (hit.pile, hit.card_index) {
                    (PileId::Stock, _) => {
                        self.draw_from_stock();
                    }
                    (PileId::Waste, Some(idx)) if idx + 1 == self.waste.len() => {
                        let card = self.waste.pop().unwrap();
                        self.start_drag(PileId::Waste, vec![card], hit.rect, pos);
                    }
                    (PileId::Foundation(f), Some(idx))
                        if idx + 1 == self.foundations[f].len() =>
                    {
                        let card = self.foundations[f].pop().unwrap();
                        self.start_drag(PileId::Foundation(f), vec![card], hit.rect, pos);
                    }
                    (PileId::Tableau(t), Some(idx)) if self.tableau[t][idx].face_up => {
                        let slice = self.tableau[t].split_off(idx);
                        self.start_drag(PileId::Tableau(t), slice, hit.rect, pos);
                    }
                    _ => {}
                }
                false
            }
            _ => false,
        }
    }
}

// --- Fireworks Finale Engine ---

struct Particle {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    age: f64,
    max_age: f64,
    color_offset: usize,
    trail: Vec<(f64, f64)>,
}

enum FireworkState {
    Rising {
        x: f64,
        y: f64,
        vy: f64,
        target_y: f64,
        trail: Vec<(f64, f64)>,
    },
    Flash {
        x: f64,
        y: f64,
        timer: f64,
    },
    Exploding {
        particles: Vec<Particle>,
    },
}

struct Firework {
    state: FireworkState,
}

impl Firework {
    fn new_at(x: f64, width: f64, height: f64) -> Self {
            let mut rng = rand::thread_rng();
            let clamped_x = x.clamp(width * 0.15, width * 0.85);
            let target_y = rng.gen_range((height * 0.25)..(height * 0.52));
            let vy = -rng.gen_range(22.0..28.0);

            Self {
                state: FireworkState::Rising {
                    x: clamped_x,
                    y: (height - 1.0).max(0.0),
                    vy,
                    target_y,
                    trail: Vec::with_capacity(6),
                },
            }
        }

    fn new_random(width: f64, height: f64) -> Self {
        let mut rng = rand::thread_rng();
        let x = rng.gen_range((width * 0.2)..(width * 0.8));
        Self::new_at(x, width, height)
    }

    fn update(&mut self, dt: f64) -> bool {
        match &mut self.state {
            FireworkState::Rising {
                x,
                y,
                vy,
                target_y,
                trail,
            } => {
                trail.push((*x, *y));
                if trail.len() > 5 {
                    trail.remove(0);
                }

                *y += *vy * dt;
                *vy += 9.8 * dt;

                if *y <= *target_y || *vy >= 0.0 {
                    self.state = FireworkState::Flash {
                        x: *x,
                        y: *y,
                        timer: 0.0,
                    };
                }
                true
            }
            FireworkState::Flash { x, y, timer } => {
                *timer += dt;
                if *timer >= 0.24 {
                    self.state = FireworkState::Exploding {
                        particles: Self::spawn_particles(*x, *y),
                    };
                }
                true
            }
            FireworkState::Exploding { particles } => {
                for p in particles.iter_mut() {
                    p.trail.push((p.x, p.y));
                    if p.trail.len() > 3 {
                        p.trail.remove(0);
                    }

                    p.x += p.vx * dt;
                    p.y += p.vy * dt;

                    p.vy += 12.0 * dt;
                    p.vx *= 0.985;
                    p.vy *= 0.985;
                    p.age += dt;
                }

                particles.retain(|p| p.age < p.max_age);
                !particles.is_empty()
            }
        }
    }

    fn spawn_particles(origin_x: f64, origin_y: f64) -> Vec<Particle> {
        let mut rng = rand::thread_rng();
        let count = 75;
        let mut particles = Vec::with_capacity(count);

        for i in 0..count {
            let angle = (i as f64 / count as f64) * TAU + rng.gen_range(-0.08..0.08);
            let speed = rng.gen_range(8.0..26.0);
            let vx = angle.cos() * speed * 2.0;
            let vy = angle.sin() * speed;

            particles.push(Particle {
                x: origin_x,
                y: origin_y,
                vx,
                vy,
                age: 0.0,
                max_age: rng.gen_range(1.4..2.3),
                color_offset: rng.gen_range(0..PALETTE.len()),
                trail: Vec::with_capacity(4),
            });
        }
        particles
    }
}

struct FireworksShow {
    fireworks: Vec<Firework>,
    spawn_timer: f64,
    tick_count: usize,
}

impl FireworksShow {
    fn new(width: f64, height: f64) -> Self {
        let mut show = Self {
            fireworks: Vec::new(),
            spawn_timer: 0.35,
            tick_count: 0,
        };
        // Launch an immediate opening volley across the board
        for frac in [0.25, 0.5, 0.75] {
            show.fireworks
                .push(Firework::new_at(width * frac, width, height));
        }
        show
    }

    fn update(&mut self, dt: f64, width: f64, height: f64) {
        self.tick_count = self.tick_count.wrapping_add(1);
        self.spawn_timer -= dt;

        if self.spawn_timer <= 0.0 && width > 10.0 && height > 10.0 {
            self.fireworks.push(Firework::new_random(width, height));
            let mut rng = rand::thread_rng();
            self.spawn_timer = rng.gen_range(0.65..1.45);
        }

        self.fireworks.retain_mut(|fw| fw.update(dt));
    }

    fn render(&self, frame: &mut Frame) {
        let area = frame.area();
        let banner = Paragraph::new(Line::from(vec![
            Span::styled(
                " VICTORY! ",
                Style::default()
                    .fg(Color::Black)
                    .bg(Color::LightYellow)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "  [Space] Launch  [n] New Game  [b] Bg  [q] Quit",
                Style::default().fg(Color::White),
            ),
        ]));
        frame.render_widget(banner, Rect::new(area.x, area.y, area.width, 1));

        let buf = frame.buffer_mut();
        let plot = |buf: &mut Buffer, x: f64, y: f64, ch: &str, style: Style| {
            let ix = x.round() as i32;
            let iy = y.round() as i32;
            if ix >= 0 && ix < area.width as i32 && iy >= 0 && iy < area.height as i32 {
                buf[(ix as u16, iy as u16)].set_symbol(ch).set_style(style);
            }
        };

        for fw in &self.fireworks {
            match &fw.state {
                FireworkState::Rising { x, y, trail, .. } => {
                    for (i, &(tx, ty)) in trail.iter().enumerate() {
                        let color = if i < 2 {
                            Color::DarkGray
                        } else {
                            Color::Red
                        };
                        plot(buf, tx, ty, ".", Style::default().fg(color));
                    }
                    plot(
                        buf,
                        *x,
                        *y,
                        ".",
                        Style::default()
                            .fg(Color::Rgb(255, 165, 0))
                            .add_modifier(Modifier::BOLD),
                    );
                }
                FireworkState::Flash { x, y, timer } => {
                    let (symbol, color) = if *timer < 0.08 {
                        (".", Color::Rgb(255, 180, 0))
                    } else if *timer < 0.16 {
                        ("o", Color::LightYellow)
                    } else {
                        ("O", Color::White)
                    };
                    plot(
                        buf,
                        *x,
                        *y,
                        symbol,
                        Style::default().fg(color).add_modifier(Modifier::BOLD),
                    );
                }
                FireworkState::Exploding { particles } => {
                    for p in particles {
                        let life_ratio = p.age / p.max_age;
                        let color_idx =
                            (p.color_offset + (self.tick_count / 2)) % PALETTE.len();
                        let active_color = if life_ratio > 0.82 {
                            Color::DarkGray
                        } else {
                            PALETTE[color_idx]
                        };

                        for (i, &(tx, ty)) in p.trail.iter().enumerate() {
                            if life_ratio < 0.75 {
                                let trail_char = if i == 0 { "." } else { "·" };
                                plot(
                                    buf,
                                    tx,
                                    ty,
                                    trail_char,
                                    Style::default()
                                        .fg(active_color)
                                        .add_modifier(Modifier::DIM),
                                );
                            }
                        }

                        let head_char = if life_ratio > 0.75 {
                            "."
                        } else if (self.tick_count + p.color_offset) % 4 == 0 {
                            "+"
                        } else {
                            "*"
                        };

                        let mut style = Style::default().fg(active_color);
                        if life_ratio < 0.6 {
                            style = style.add_modifier(Modifier::BOLD);
                        }

                        plot(buf, p.x, p.y, head_char, style);
                    }
                }
            }
        }
    }
}

// --- Layout & Card Widgets ---

struct BoardLayout {
    _hud: Rect,
    stock: Rect,
    waste: Rect,
    foundations: [Rect; 4],
    tableau_cols: [Rect; 7],
    card_width: u16,
    card_height: u16,
}

fn compute_layout(area: Rect, small: bool) -> BoardLayout {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),                         // HUD
            Constraint::Length(if small { 5 } else { 8 }), // Top row (7-tall card + top/bottom borders)
            Constraint::Length(if small { 1 } else { 0 }), // Gap between top row and stacks
            Constraint::Min(10),                           // Tableau
        ])
        .split(area);

    let gap: u16 = 1;
    let (card_width, card_height) = if small {
        (6, 5)
    } else {
        let avail_w = area.width.saturating_sub(gap * 6);
        ((avail_w / 7).clamp(5, 11), 7)
    };

    let total_grid_w = card_width * 7 + gap * 6;
    let x_start = area.x + area.width.saturating_sub(total_grid_w) / 2;
    let col_x = |idx: usize| -> u16 { x_start + (idx as u16) * (card_width + gap) };

    let top_y = chunks[1].y;
    let tab_y = chunks[3].y;    // Moved from chunks[2]
    let tab_h = chunks[3].height; // Moved from chunks[2]

    let mut foundations = [Rect::default(); 4];
    for (i, slot) in foundations.iter_mut().enumerate() {
        *slot = Rect::new(col_x(i + 3), top_y, card_width, card_height);
    }

    let mut tableau_cols = [Rect::default(); 7];
    for (i, col) in tableau_cols.iter_mut().enumerate() {
        *col = Rect::new(col_x(i), tab_y, card_width, tab_h);
    }

    BoardLayout {
        _hud: chunks[0],
        stock: Rect::new(col_x(0), top_y, card_width, card_height),
        waste: Rect::new(col_x(1), top_y, card_width, card_height),
        foundations,
        tableau_cols,
        card_width,
        card_height,
    }
}

struct CardWidget {
    card: Card,
    compact_top: bool,
    small: bool,
}

impl Widget for CardWidget {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < 3 || area.height < 2 {
            return;
        }

        if !self.card.face_up {
            let fill_style = Style::default().fg(Color::Cyan).bg(Color::DarkGray);
            if self.small {
                for y in area.y..area.bottom() {
                    for x in area.x..area.right() {
                        let ch = if (x + y) % 2 == 0 { "╱" } else { "╲" };
                        buf[(x, y)].set_symbol(ch).set_style(fill_style);
                    }
                }
                return;
            }
            let back_style = Style::default().fg(Color::LightBlue).bg(Color::DarkGray);
            draw_box_frame(area, buf, back_style);
            for y in (area.y + 1)..area.bottom().saturating_sub(1) {
                for x in (area.x + 1)..area.right().saturating_sub(1) {
                    let ch = if (x + y) % 2 == 0 { "╱" } else { "╲" };
                    buf[(x, y)].set_symbol(ch).set_style(fill_style);
                }
            }
            return;
        }

        let fg = if self.card.suit.is_red() {
            Color::Red
        } else {
            Color::Black
        };
        let face_style = Style::default()
            .fg(fg)
            .bg(Color::White)
            .add_modifier(Modifier::BOLD);

        if self.small {
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    buf[(x, y)].set_symbol(" ").set_style(face_style);
                }
            }

            let rank = self.card.rank_str();
            let suit = self.card.suit.symbol();

            write_str(buf, area.x, area.y, area.right(), rank, face_style);
            write_str(buf, area.x + rank.len() as u16, area.y, area.right(), suit, face_style);

            let bot_y = area.bottom().saturating_sub(1);
            let suit_x = area.right().saturating_sub(1);
            let rank_x = suit_x.saturating_sub(rank.len() as u16);
            write_str(buf, rank_x, bot_y, area.right(), rank, face_style);
            write_str(buf, suit_x, bot_y, area.right(), suit, face_style);
            return;
        }

        let border_style = Style::default().fg(Color::Gray).bg(Color::White);
        draw_box_frame(area, buf, border_style);
        for y in (area.y + 1)..area.bottom().saturating_sub(1) {
            for x in (area.x + 1)..area.right().saturating_sub(1) {
                buf[(x, y)].set_symbol(" ").set_style(face_style);
            }
        }

        let rank = self.card.rank_str();
        let suit = self.card.suit.symbol();
        write_str(buf, area.x + 1, area.y + 1, area.right().saturating_sub(1), rank, face_style);

        let suit_x = area.x + 1 + rank.len() as u16;
        if suit_x < area.right().saturating_sub(1) {
            write_str(buf, suit_x, area.y + 1, area.right().saturating_sub(1), suit, face_style);
        }

        if !self.compact_top && area.height >= 5 {
            let mid_x = area.x + area.width / 2;
            let mid_y = area.y + area.height / 2;

            write_str(
                buf,
                mid_x,
                mid_y,
                area.right().saturating_sub(1),
                suit,
                face_style,
            );

            let bot_y = area.y + area.height - 2;
            let bot_x = area.right().saturating_sub(1 + rank.len() as u16);
            if bot_x > area.x {
                write_str(
                    buf,
                    bot_x,
                    bot_y,
                    area.right().saturating_sub(1),
                    rank,
                    face_style,
                );
            }
        }
    }
}

struct EmptySlotWidget<'a> {
    label: &'a str,
    style: Style,
    small: bool,
}

impl Widget for EmptySlotWidget<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.width < 3 || area.height < 2 {
            return;
        }
        if self.small {
            let bg_style = Style::default().bg(Color::DarkGray);
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    buf[(x, y)].set_symbol(" ").set_style(bg_style);
                }
            }
            if area.height >= 3 && area.width >= 2 {
                let cy = area.y + area.height / 2;
                let cx = area.x + area.width.saturating_sub(self.label.len() as u16) / 2;
                let label_style = Style::default().fg(Color::Gray).bg(Color::DarkGray);
                write_str(buf, cx, cy, area.right(), self.label, label_style);
            }
            return;
        }
        let opaque = Style::default().bg(Color::Reset);
        for y in (area.y + 1)..area.bottom().saturating_sub(1) {
            for x in (area.x + 1)..area.right().saturating_sub(1) {
                buf[(x, y)].set_symbol(" ").set_style(opaque);
            }
        }
        draw_box_frame(area, buf, self.style);
        if area.height >= 3 {
            let cy = area.y + area.height / 2;
            let cx = area.x + area.width.saturating_sub(self.label.len() as u16) / 2;
            write_str(buf, cx, cy, area.right().saturating_sub(1), self.label, self.style);
        }
    }
}

fn draw_box_frame(area: Rect, buf: &mut Buffer, style: Style) {
    let bounds = buf.area();
    let clipped = area.intersection(*bounds);
    if clipped.width < 3 || clipped.height < 2 {
        return;
    }

    let left = clipped.x;
    let right = clipped.right().saturating_sub(1);
    let top = clipped.y;
    let bottom = clipped.bottom().saturating_sub(1);

    for x in (left + 1)..right {
        buf[(x, top)].set_symbol("─").set_style(style);
        buf[(x, bottom)].set_symbol("─").set_style(style);
    }
    for y in (top + 1)..bottom {
        buf[(left, y)].set_symbol("│").set_style(style);
        buf[(right, y)].set_symbol("│").set_style(style);
    }

    buf[(left, top)].set_symbol("┌").set_style(style);
    buf[(right, top)].set_symbol("┐").set_style(style);
    buf[(left, bottom)].set_symbol("└").set_style(style);
    buf[(right, bottom)].set_symbol("┘").set_style(style);
}

fn write_str(buf: &mut Buffer, mut x: u16, y: u16, max_x: u16, s: &str, style: Style) {
    for ch in s.chars() {
        if x >= max_x {
            break;
        }
        buf[(x, y)].set_symbol(&ch.to_string()).set_style(style);
        x += 1;
    }
}

// --- Application Wrapper ---

struct App {
    mode: GameMode,
    solitaire: SolitaireState,
    fireworks: Option<FireworksShow>,
    pond: Pond,
    background_enabled: bool,
    small_mode: bool,
}

impl App {
    fn new() -> Self {
        let no_bg = std::env::args().skip(1).any(|a| a == "--no-background");
        let small_mode = std::env::args().skip(1).any(|a| a == "--small");
        Self {
            mode: GameMode::Playing,
            solitaire: SolitaireState::new_deal(),
            fireworks: None,
            pond: Pond::new(),
            background_enabled: !no_bg,
            small_mode,
        }
    }

    fn trigger_victory(&mut self, width: f64, height: f64) {
        self.mode = GameMode::Victory;
        self.solitaire.drag = None;
        self.fireworks = Some(FireworksShow::new(width, height));
    }

    fn restart(&mut self) {
        self.mode = GameMode::Playing;
        self.solitaire = SolitaireState::new_deal();
        self.fireworks = None;
    }

    fn render_board(&mut self, frame: &mut Frame) {
        let area = frame.area();
        let layout = compute_layout(area, self.small_mode);
        self.solitaire.hit_regions.clear();

        // ... [HUD rendering unchanged] ...

        let slot_style = Style::default().fg(Color::DarkGray);

        // Stock
        if self.solitaire.stock.is_empty() {
            frame.render_widget(
                EmptySlotWidget {
                    label: "↺",
                    style: slot_style,
                    small: self.small_mode,
                },
                layout.stock,
            );
        } else {
            frame.render_widget(
                CardWidget {
                    card: Card {
                        suit: Suit::Spades,
                        rank: 1,
                        face_up: false,
                    },
                    compact_top: false,
                    small: self.small_mode,
                },
                layout.stock,
            );
        }
        self.solitaire.hit_regions.push(HitRegion {
            rect: layout.stock,
            pile: PileId::Stock,
            card_index: None,
        });

        // Waste
        frame.render_widget(
            EmptySlotWidget {
                label: "W",
                style: slot_style,
                small: self.small_mode,
            },
            layout.waste,
        );
        self.solitaire.hit_regions.push(HitRegion {
            rect: layout.waste,
            pile: PileId::Waste,
            card_index: None,
        });
        if let Some(&top_waste) = self.solitaire.waste.last() {
            let idx = self.solitaire.waste.len() - 1;
            frame.render_widget(
                CardWidget {
                    card: top_waste,
                    compact_top: false,
                    small: self.small_mode,
                },
                layout.waste,
            );
            self.solitaire.hit_regions.push(HitRegion {
                rect: layout.waste,
                pile: PileId::Waste,
                card_index: Some(idx),
            });
        }

        // Foundations
        let f_labels = ["♠", "♥", "♣", "♦"];
        for (f_idx, &f_rect) in layout.foundations.iter().enumerate() {
            frame.render_widget(
                EmptySlotWidget {
                    label: f_labels[f_idx],
                    style: slot_style,
                    small: self.small_mode,
                },
                f_rect,
            );
            self.solitaire.hit_regions.push(HitRegion {
                rect: f_rect,
                pile: PileId::Foundation(f_idx),
                card_index: None,
            });

            if let Some(&top_card) = self.solitaire.foundations[f_idx].last() {
                let c_idx = self.solitaire.foundations[f_idx].len() - 1;
                frame.render_widget(
                    CardWidget {
                        card: top_card,
                        compact_top: false,
                        small: self.small_mode,
                    },
                    f_rect,
                );
                self.solitaire.hit_regions.push(HitRegion {
                    rect: f_rect,
                    pile: PileId::Foundation(f_idx),
                    card_index: Some(c_idx),
                });
            }
        }

                // Tableau
        for (t_idx, &col_rect) in layout.tableau_cols.iter().enumerate() {
            let base_slot = Rect::new(
                col_rect.x,
                col_rect.y,
                layout.card_width,
                layout.card_height.min(col_rect.height),
            );
            frame.render_widget(
                EmptySlotWidget {
                    label: "K",
                    style: slot_style,
                    small: self.small_mode,
                },
                base_slot,
            );
            self.solitaire.hit_regions.push(HitRegion {
                rect: base_slot,
                pile: PileId::Tableau(t_idx),
                card_index: None,
            });

            let cards = &self.solitaire.tableau[t_idx];
            if cards.is_empty() {
                continue;
            }

            // In small mode, step by 1 to show only the top row of each card.
            let step_y = if self.small_mode {
                1
            } else {
                col_rect
                    .height
                    .saturating_sub(layout.card_height)
                    .checked_div(cards.len().saturating_sub(1) as u16)
                    .unwrap_or(2)
                    .clamp(1, 2)
            };

            for (c_idx, &card) in cards.iter().enumerate() {
                let y = col_rect.y.saturating_add((c_idx as u16) * step_y);
                let h = layout.card_height.min(col_rect.bottom().saturating_sub(y));
                if h < 2 {
                    break;
                }
                let card_rect = Rect::new(col_rect.x, y, layout.card_width, h);
                let compact_top = c_idx + 1 < cards.len();

                frame.render_widget(
                    CardWidget {
                        card,
                        compact_top,
                        small: self.small_mode,
                    },
                    card_rect,
                );
                self.solitaire.hit_regions.push(HitRegion {
                    rect: card_rect,
                    pile: PileId::Tableau(t_idx),
                    card_index: Some(c_idx),
                });
            }
        }

        // Dragged cards on top
        // Dragged cards on top
        if let Some(drag) = &self.solitaire.drag {
            let start_x = drag.cursor_col.saturating_sub(drag.grab_offset_x);
            let start_y = drag.cursor_row.saturating_sub(drag.grab_offset_y);
            for (i, &card) in drag.cards.iter().enumerate() {
                // Match the tableau overlap in small mode
                let step = if self.small_mode { 1 } else { 2 };
                let y = start_y.saturating_add((i as u16).saturating_mul(step));
                
                if start_x >= area.right() || y >= area.bottom() {
                    break;
                }
                let raw_rect = Rect::new(start_x, y, layout.card_width, layout.card_height);
                let visible_rect = raw_rect.intersection(area);
                if visible_rect.width >= 3 && visible_rect.height >= 2 {
                    frame.render_widget(
                        CardWidget {
                            card,
                            compact_top: i + 1 < drag.cards.len(),
                            small: self.small_mode,
                        },
                        visible_rect,
                    );
                }
            }
        }
    }

}

fn main() -> io::Result<()> {
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new();
    let tick_rate = Duration::from_millis(33); // ~30 FPS
    let mut last_tick = Instant::now();
    let mut last_frame = Instant::now();

    loop {
        // Advance pond time every frame regardless of mode; cheap and keeps
        // the animation seamless if the user toggles 'b' mid-game.
        let frame_now = Instant::now();
        let frame_dt = frame_now.duration_since(last_frame).as_secs_f64();
        last_frame = frame_now;
        app.pond.update(frame_dt);

        terminal.draw(|f| {
            let area = f.area();
            if app.background_enabled {
                app.pond.render(f.buffer_mut(), area);
            }
            match app.mode {
                GameMode::Playing => app.render_board(f),
                GameMode::Victory => {
                    if let Some(show) = &app.fireworks {
                        show.render(f);
                    }
                }
            }
        })?;

        let timeout = tick_rate.saturating_sub(last_tick.elapsed());
        if event::poll(timeout)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('n') => app.restart(),
                    KeyCode::Char('b') => {
                        app.background_enabled = !app.background_enabled
                    }
                    KeyCode::Char('w') if app.mode == GameMode::Playing => {
                        let area = terminal.size()?;
                        app.trigger_victory(area.width as f64, area.height as f64);
                    }
                    KeyCode::Char(' ') if app.mode == GameMode::Victory => {
                        let area = terminal.size()?;
                        if let Some(show) = &mut app.fireworks {
                            show.fireworks.push(Firework::new_random(
                                area.width as f64,
                                area.height as f64,
                            ));
                        }
                    }
                    _ => {}
                },
                Event::Mouse(mouse) if app.mode == GameMode::Playing => {
                    if app.solitaire.handle_mouse(mouse) {
                        let area = terminal.size()?;
                        app.trigger_victory(area.width as f64, area.height as f64);
                    }
                }
                _ => {}
            }
        }

        if last_tick.elapsed() >= tick_rate {
            let dt = last_tick.elapsed().as_secs_f64();
            let area = terminal.size()?;
            if let (GameMode::Victory, Some(show)) = (app.mode, &mut app.fireworks) {
                show.update(dt, area.width as f64, area.height as f64);
            }
            last_tick = Instant::now();
        }
    }

    terminal.show_cursor()?;
    Ok(())
}