use lumenview_api::{Side, Timeframe};

use crate::entry::Ote;
use crate::killzone::Killzones;

macro_rules! types {
    ($($(#[$meta:meta])* $kind:ident $name:ident $body:tt)*) => {$(
        #[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
        #[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
        #[serde(rename_all = "camelCase")]
        $(#[$meta])*
        pub $kind $name $body
    )*};
}

pub(crate) use types;

types! {
    /// Asia ends when London opens. Overlap is London and New York together.
    #[derive(Copy, Eq, Hash)]
    enum SessionKind { Asia, London, NewYork, Overlap }

    #[derive(Copy, Eq, Hash)]
    enum Direction { Up, Flat, Down }

    #[derive(Copy, Eq, Hash)]
    enum Bias { Bullish, Neutral, Bearish }

    #[derive(Copy, Eq, Hash)]
    enum StructureState { Bullish, Bearish, Ranging }

    /// Where the price is within the current range.
    #[derive(Copy, Eq, Hash)]
    enum Location { Premium, Equilibrium, Discount }

    #[derive(Copy, Eq, Hash)]
    enum Grade { Low, Normal, High }

    /// Bos: structure broken in the direction of the trend. Choch: against it.
    #[derive(Copy, Eq, Hash)]
    enum BreakKind { Bos, Choch }

    /// A candle closed beyond a swing.
    #[derive(Copy)]
    struct Break {
        pub kind: BreakKind,
        /// Up or down.
        pub direction: Direction,
        /// The level that broke.
        pub price: f64,
        /// Begin of the candle that closed beyond it.
        pub time: i64,
        /// The swing that made the level.
        pub from: i64,
    }

    /// Higher or lower than the swing before on the same side, then high or low.
    #[derive(Copy, Eq, Hash)]
    enum SwingLabel { Hh, Hl, Lh, Ll }

    #[derive(Copy)]
    struct Swing {
        pub time: i64,
        pub price: f64,
        pub high: bool,
        /// None for the first one on its side.
        pub label: Option<SwingLabel>,
    }

    /// How far a price is from the current one, above 0 if it lies higher.
    #[derive(Copy)]
    struct Distance {
        /// In pips, or in points if `unit` says so.
        pub pips: f64,
        /// In average true ranges of the timeframe on the chart.
        pub atr: Option<f64>,
    }

    #[derive(Copy, Eq, Hash)]
    enum Unit { Pips, Points }

    #[derive(Copy, Eq, Hash)]
    enum ZoneKind { OrderBlock, FairValueGap }

    /// Closed candles made it and no candle has closed beyond it.
    struct Zone {
        pub kind: ZoneKind,
        /// Up: expected to hold a falling price.
        pub direction: Direction,
        pub top: f64,
        pub bottom: f64,
        /// Begin of the candle it starts at.
        pub time: i64,
        /// 0 to 10.
        pub strength: u8,
        /// How often the price came back to it.
        pub touches: u32,
        /// `None` without a current price, 0 inside.
        pub distance: Option<Distance>,
    }

    #[derive(Copy, Eq, Hash, PartialOrd, Ord)]
    enum LevelKind {
        PreviousDay, PreviousWeek, Asia, London, NewYork, Equal, Swing,
    }

    /// Swept: went beyond and closed back within three candles. Broken: stayed
    /// beyond for three closes, at once or after a sweep. Testing: beyond, but not decided yet.
    #[derive(Copy, Eq, Hash)]
    enum LevelState { Open, Testing, Swept, Broken }

    struct Level {
        pub kind: LevelKind,
        /// The high of what `kind` names, otherwise its low.
        pub high: bool,
        pub price: f64,
        /// Since when it exists.
        pub time: i64,
        pub state: LevelState,
        /// When the price first went beyond.
        pub reached: Option<i64>,
        /// Since when it stays beyond. Later than `reached` if it was swept before.
        pub broken: Option<i64>,
        pub distance: Option<Distance>,
    }

    struct SessionRange {
        pub kind: SessionKind,
        pub from: i64,
        pub to: i64,
        pub high: f64,
        pub low: f64,
        pub complete: bool,
    }

    #[derive(Copy, Eq, Hash)]
    enum Quality {
        Live,
        /// The last price is older than a minute, or there is no connection.
        Delayed,
        /// Candles are missing that were there at the same time on other days.
        Gaps,
        /// Currencies rest at weekends.
        Closed,
    }

    #[derive(Copy, Eq, Hash)]
    enum Light { Green, Yellow, Red }

    /// When a session is, on the server's clock.
    #[derive(Copy)]
    struct SessionTime {
        pub kind: SessionKind,
        pub from: i64,
        pub to: i64,
    }

    struct Data {
        pub quality: Quality,
        /// Missing M15 candles within the last day.
        pub missing: u32,
        pub spread: Option<f64>,
        /// Of the average true range of this timeframe, in percent.
        pub spread_of_atr: Option<f64>,
        /// Compared with the median since the analysis was opened.
        pub spread_ratio: Option<f64>,
        pub spread_light: Option<Light>,
        /// From this on trading makes no sense, in percent of the average true range.
        pub spread_limit: f64,
        /// Whether the server's clock is known. Without it there are no sessions.
        pub clock: bool,
        pub session: Option<SessionKind>,
        /// All that are open now, as with hours of the user several can be.
        pub open: Vec<SessionKind>,
        /// Asia, London and New York as far as they are today, a day being one of the server.
        pub sessions: Vec<SessionTime>,
    }

    struct Row {
        pub timeframe: Timeframe,
        pub trend: Option<Direction>,
        pub structure: Option<StructureState>,
        pub last_break: Option<Break>,
        /// Of the last closed candle, against the same time of the 20 days before.
        pub volume: Option<Grade>,
        pub volume_ratio: Option<f64>,
        pub bias: Option<Bias>,
    }

    struct Range {
        pub high: f64,
        pub low: f64,
        pub mid: f64,
        pub location: Option<Location>,
    }

    struct Structure {
        pub state: Option<StructureState>,
        pub bos: Option<Break>,
        pub choch: Option<Break>,
        pub range: Option<Range>,
        /// From its low to its high.
        pub range_width: Option<Distance>,
        /// The last few, older first.
        pub swings: Vec<Swing>,
        pub swing_high: Option<Distance>,
        pub swing_low: Option<Distance>,
        pub next_zone: Option<Zone>,
        /// Only from the RSI, up: the price made a lower low, momentum did not.
        pub divergence: Option<Direction>,
    }

    struct BiasCard {
        pub bias: Bias,
        /// The timeframes of the matrix that agree with it.
        pub agree: u32,
        pub known: u32,
        pub location: Option<Location>,
        /// From the MACD on the shortest timeframe that leads the bias, H4 unless the user chose others.
        pub momentum: Option<Direction>,
    }

    /// All of it counts ticks. Brokers have no real volume for currencies.
    struct TickVolume {
        /// Compared with the same time on the 20 days before.
        pub ratio: Option<f64>,
        pub grade: Option<Grade>,
        pub vwap: Option<f64>,
        pub vwap_distance: Option<Distance>,
        pub poc_distance: Option<Distance>,
        pub vah_distance: Option<Distance>,
        pub val_distance: Option<Distance>,
        /// Of the day, or of the one before while it is young.
        pub profile: Option<Profile>,
        pub session_profile: Option<SessionProfile>,
        pub spike: Option<Spike>,
        /// Down: a higher high with less volume. Up: a lower low with less.
        pub divergence: Option<Direction>,
        /// Always `None`: the server does not tell who bought and who sold.
        pub delta: Option<f64>,
    }

    struct Profile {
        pub from: i64,
        pub to: i64,
        pub poc: f64,
        pub vah: f64,
        pub val: f64,
        pub bottom: f64,
        pub step: f64,
        /// From the bottom up, the largest is 1.
        pub rows: Vec<f64>,
        /// Where little was traded between two busy areas, from the bottom up.
        /// The price often passes them quickly.
        pub low: Vec<PriceArea>,
    }

    #[derive(Copy)]
    struct PriceArea {
        pub top: f64,
        pub bottom: f64,
    }

    /// Of the newest session that has begun, or of the one before while it is young.
    struct SessionProfile {
        pub kind: SessionKind,
        pub profile: Profile,
    }

    #[derive(Copy)]
    struct Spike {
        pub price: f64,
        pub time: i64,
        pub ratio: f64,
    }

    struct Atr {
        pub timeframe: Timeframe,
        pub price: f64,
        pub pips: f64,
    }

    struct Volatility {
        /// M15, H1 and H4.
        pub atr: Vec<Atr>,
        /// The average range of the last 14 days, in pips.
        pub day_expected: Option<f64>,
        pub day_range: Option<f64>,
        /// `day_range` of `day_expected`, in percent.
        pub day_used: Option<f64>,
        /// Where the day would end if it reached its usual range.
        pub day_high: Option<f64>,
        pub day_low: Option<f64>,
        pub regime: Option<Grade>,
    }

    #[derive(Copy, Eq, Hash)]
    enum SetupKind { SweepChochOrderBlock, FvgRetest, RangePlay }

    #[derive(Copy, Eq, Hash)]
    enum Check { HtfBias, Sweep, Choch, Zone, Volume, Session }

    #[derive(Copy)]
    struct Checked {
        pub check: Check,
        /// `None`: cannot be told.
        pub met: Option<bool>,
        /// Its part of the 10 points.
        pub weight: f64,
    }

    #[derive(Copy, Eq, Hash)]
    enum Reason {
        /// The spread takes 30 % of the average true range or more.
        Spread,
        NoLiveData,
        DailyLoss,
        MaxLoss,
    }

    #[derive(Copy, Eq, Hash)]
    enum SetupState {
        /// Complete, and the price is at the entry.
        Active,
        Watch,
        None,
        /// See `reasons`.
        NoTrade,
    }

    struct Plan {
        pub entry: f64,
        pub stop: f64,
        pub target: f64,
        pub stop_distance: Distance,
        pub target_distance: Distance,
        pub reward: f64,
    }

    struct Setup {
        pub state: SetupState,
        pub reasons: Vec<Reason>,
        pub side: Option<Side>,
        pub kind: Option<SetupKind>,
        /// 0 to 10.
        pub score: u8,
        pub checks: Vec<Checked>,
        /// An idea from past candles, not advice.
        pub plan: Option<Plan>,
    }

    #[derive(Copy, Eq, Hash)]
    enum LotsProblem {
        /// No risk set, or no plan.
        Missing,
        /// The broker did not tell something that is needed.
        NotComputable,
        /// Even the smallest volume risks more.
        TooSmall,
    }

    /// Only shown. The limits for orders of an AI are those of the guard.
    struct Risk {
        pub currency: String,
        pub percent: Option<f64>,
        /// What the stop would cost with `lots`.
        pub money: Option<f64>,
        pub lots: Option<f64>,
        pub lots_problem: Option<LotsProblem>,
        /// `None`: no limit set, or not known right now.
        pub daily_left: Option<f64>,
        pub daily_set: bool,
        /// The whole limit in money.
        pub daily_limit: Option<f64>,
        /// The balance at midnight on the broker's clock, from which it counts.
        pub daily_from: Option<f64>,
        pub max_left: Option<f64>,
        pub max_set: bool,
        pub max_limit: Option<f64>,
    }

    #[derive(Copy, Eq, Hash)]
    enum NoteKind { Swept, Broken, Bos, Choch, SpreadHigh, SetupActive }

    struct Note {
        /// Begin of the candle, or the moment, on the server's clock.
        pub time: i64,
        pub kind: NoteKind,
        pub timeframe: Option<Timeframe>,
        pub level: Option<LevelKind>,
        /// Whether `level` is a high.
        pub high: Option<bool>,
        pub direction: Option<Direction>,
        pub price: Option<f64>,
    }

    struct Analysis {
        /// Changes with everything else in here.
        pub revision: String,
        pub symbol: String,
        pub timeframe: Timeframe,
        pub digits: u32,
        pub unit: Unit,
        pub price: Option<f64>,
        pub data: Data,
        /// M15, H1, H4 and D1.
        pub matrix: Vec<Row>,
        pub bias: BiasCard,
        pub structure: Structure,
        /// From the highest price to the lowest.
        pub levels: Vec<Level>,
        pub tick_volume: TickVolume,
        pub volatility: Volatility,
        pub setup: Setup,
        pub risk: Risk,
        /// The newest first.
        pub log: Vec<Note>,
    }

    /// What can be drawn over the candles.
    struct Overlays {
        pub revision: String,
        pub symbol: String,
        pub timeframe: Timeframe,
        /// Begin of the newest candle the lists below have a value for. They
        /// count backwards from it, one value per closed candle.
        pub end: i64,
        /// Candles of the two averages (EMA) below, 50 and 200 unless the user set others. Their names stay.
        pub averages: [usize; 2],
        pub ema50: Vec<Option<f64>>,
        pub ema200: Vec<Option<f64>>,
        /// Begins anew each day. Empty from D1 on.
        pub vwap: Vec<Option<f64>>,
        pub sessions: Vec<SessionRange>,
        pub levels: Vec<Level>,
        pub zones: Vec<Zone>,
        pub swings: Vec<Swing>,
        pub breaks: Vec<Break>,
        pub range: Option<Range>,
        pub range_from: Option<i64>,
        /// Where a pullback in the trend is awaited. `None` without a trend.
        pub ote: Option<Ote>,
        /// By New York's clock. `None` as long as the server's clock is unknown.
        pub killzones: Option<Killzones>,
        pub profile: Option<Profile>,
        pub session_profile: Option<SessionProfile>,
        pub day_from: Option<i64>,
        pub day_high: Option<f64>,
        pub day_low: Option<f64>,
    }
}

impl Direction {
    pub(crate) fn of(up: bool) -> Self {
        if up { Self::Up } else { Self::Down }
    }
}

/// Up to `digits` decimals, so that equal content stays equal.
pub(crate) fn round(v: f64, digits: u32) -> f64 {
    let scale = 10f64.powi(digits as i32);
    // Adding 0 turns -0 into 0.
    (v * scale).round() / scale + 0.0
}
