//! Fan and pump channels: what a device that drives fans (a fan hub, an AIO cooler)
//! offers the service's fan controller.
//!
//! A device lists its channels with [`crate::Device::fan_channels`]; the service
//! sets them with [`crate::Device::set_fan`] and reads them back with
//! [`crate::Device::fan_readings`], all on the device's own worker thread. A channel
//! the user hasn't put under Candela's control is never set, and drivers do no fan
//! I/O for it (see [`crate::Device::fan_readings`]).

use serde::{Deserialize, Serialize};

/// What a channel moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FanKind {
    Fan,
    /// A liquid cooler's pump: never below its [`FanChannel::floor`].
    Pump,
}

/// One speed-controlled output: a hub port with a chain of fans, an AIO's pump.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FanChannel {
    /// Stable id within the device, such as `"port1"` or `"pump"`.
    pub id: String,
    /// Shown in the UI, such as `"Port 1"`.
    pub name: String,
    pub kind: FanKind,
    /// How many fans run on it (1 for a pump; 0 when none are known to be attached).
    pub fans: u8,
    /// The channel reports its speed.
    pub has_rpm: bool,
    /// The lowest duty the hardware runs at, in percent; lower commands are raised
    /// to it (the SL-INF hub floors at 10 %).
    pub min_duty: f32,
    /// The highest duty, in percent (100).
    pub max_duty: f32,
    /// A pump's safety minimum in percent: nothing below it is ever sent, and the
    /// service refuses settings below it. `None` for fans.
    pub floor: Option<f32>,
    /// 0 % stops the fans (zero-rpm mode). When false they keep turning at
    /// `min_duty` however low the command.
    pub can_stop: bool,
    /// [`FanSet::Hardware`] hands the channel to something that sets its speed (the
    /// motherboard, the device's stored settings). False where nothing takes over
    /// (the Commander Pro keeps the last duty; the wireless SL-INF is no longer
    /// refreshed): such channels get a speed of their own when Candela stops.
    #[serde(default = "yes")]
    pub can_hand_back: bool,
    /// The device keeps the last duty while the PC is off or restarts (without power,
    /// known or assumed to be safe, or for as long as its supply has standby power)
    /// and runs it at the next start, whoever starts the PC: at a shutdown such a
    /// channel gets its exit speed, not the speed it runs at.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keeps_without_power: bool,
    /// The device always runs the channel itself once Candela lets go, whatever it
    /// was set to (its session ends, or its driver puts its own setup back): then
    /// that is the only exit setting there is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_hands_back: bool,
    /// Its driver always leaves the channel at full speed when Candela lets go,
    /// whatever it was set to (the pumps of Corsair's older Asetek coolers): then full
    /// speed is the only exit setting there is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub left_at_full: bool,
    /// Each new speed can be seen on it (Lian Li's wireless fans show the look saved in
    /// them for a moment): while it follows a curve it keeps its speed until the curve
    /// asks for another one for good, so a temperature that jumps about doesn't make one
    /// new speed after the other.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steady: bool,
    /// How Candela's emergency service can make the channel safe after Candela ended
    /// without letting go of it (a crash, a freeze): set by the driver.
    #[serde(default, skip_serializing_if = "RescueBy::not_known")]
    pub rescued_by: RescueBy,
}

/// How the emergency service rescues a channel ([`FanChannel::rescued_by`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RescueBy {
    /// Its driver has no rescue: the emergency service leaves the channel as it is.
    #[default]
    NotKnown,
    /// One [`crate::Device::set_fan`] on a device that was only opened, never
    /// started, reaches it (within the call, with the readings after it, or, where
    /// the driver first says "not yet", when the call is repeated every few seconds),
    /// and the [`FanSet::Release`] after it doesn't take it back. A test of the
    /// driver shows it.
    OneSet,
    /// The device goes back to its own control by itself once Candela stops sending,
    /// as its protocol description says, with a time: nothing to do.
    Itself,
}

impl RescueBy {
    pub fn not_known(&self) -> bool {
        *self == RescueBy::NotKnown
    }
}

fn yes() -> bool {
    true
}

impl FanChannel {
    /// A fan channel with `fans` fans, a tachometer, 0-100 % and no stop.
    pub fn fan(id: impl Into<String>, name: impl Into<String>, fans: u8) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: FanKind::Fan,
            fans,
            has_rpm: true,
            min_duty: 0.0,
            max_duty: 100.0,
            floor: None,
            can_stop: false,
            can_hand_back: true,
            keeps_without_power: false,
            only_hands_back: false,
            left_at_full: false,
            steady: false,
            rescued_by: RescueBy::NotKnown,
        }
    }

    /// A pump channel that never goes below `floor` percent.
    pub fn pump(id: impl Into<String>, name: impl Into<String>, floor: f32) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind: FanKind::Pump,
            fans: 1,
            has_rpm: true,
            min_duty: floor,
            max_duty: 100.0,
            floor: Some(floor),
            can_stop: false,
            can_hand_back: true,
            keeps_without_power: false,
            only_hands_back: false,
            left_at_full: false,
            steady: false,
            rescued_by: RescueBy::NotKnown,
        }
    }

    pub fn with_min_duty(mut self, min_duty: f32) -> Self {
        self.min_duty = min_duty;
        self
    }

    pub fn with_rpm(mut self, has_rpm: bool) -> Self {
        self.has_rpm = has_rpm;
        self
    }

    pub fn with_stop(mut self, can_stop: bool) -> Self {
        self.can_stop = can_stop;
        self
    }

    /// Nothing takes the channel over when Candela hands it back.
    pub fn without_hand_back(mut self) -> Self {
        self.can_hand_back = false;
        self
    }

    /// The device keeps the last duty without the PC
    /// ([`FanChannel::keeps_without_power`]).
    pub fn kept_without_power(mut self) -> Self {
        self.keeps_without_power = true;
        self
    }

    /// The device always takes the channel back by itself
    /// ([`FanChannel::only_hands_back`]).
    pub fn always_handed_back(mut self) -> Self {
        (self.can_hand_back, self.only_hands_back) = (true, true);
        self
    }

    /// Its driver always leaves it at full speed ([`FanChannel::left_at_full`]).
    pub fn always_left_at_full(mut self) -> Self {
        self.left_at_full = true;
        self
    }

    /// It keeps its speed while a curve only hovers ([`FanChannel::steady`]).
    pub fn kept_steady(mut self) -> Self {
        self.steady = true;
        self
    }

    /// The emergency service rescues it with one set ([`RescueBy::OneSet`]).
    pub fn rescued_by_one_set(mut self) -> Self {
        self.rescued_by = RescueBy::OneSet;
        self
    }

    /// The device takes the channel back by itself once Candela stops sending
    /// ([`RescueBy::Itself`]).
    pub fn rescued_by_itself(mut self) -> Self {
        self.rescued_by = RescueBy::Itself;
        self
    }

    /// The lowest duty ever sent: the hardware minimum or the pump floor, whichever
    /// is higher.
    pub fn lowest_duty(&self) -> f32 {
        self.min_duty.max(self.floor.unwrap_or(0.0))
    }

    /// `duty` (percent) within the channel's limits; never below the pump floor.
    /// Not-a-number counts as full speed.
    pub fn clamp(&self, duty: f32) -> f32 {
        let high = self.max_duty.clamp(0.0, 100.0);
        let low = self.lowest_duty().clamp(0.0, high);
        if duty.is_nan() {
            return high;
        }
        duty.clamp(low, high)
    }
}

/// What the service asks of a channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FanSet {
    /// Run at this duty in percent. The driver keeps it within the channel's limits
    /// (never below a pump's floor) and refreshes it if the hardware needs that.
    Duty(f32),
    /// Hand the channel back to the motherboard or the device's own control (a hub
    /// port's PWM input, an AIO's motherboard header).
    Hardware,
    /// Candela stops managing the channel: the driver stops refreshing it and may
    /// let go of connections it opened only for fan control. The service sends the
    /// channel's exit setting first; a driver that still holds it back sends it now.
    Release,
}

/// The current speed of one channel.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FanReading {
    /// [`FanChannel::id`].
    pub channel: String,
    /// `None` when the channel has no tachometer or no fresh reading.
    pub rpm: Option<u32>,
    /// The duty the channel runs at, when the device knows it (what Candela last
    /// sent; `None` while the motherboard drives it).
    pub duty: Option<f32>,
}

impl FanReading {
    pub fn new(channel: impl Into<String>, rpm: Option<u32>, duty: Option<f32>) -> Self {
        Self {
            channel: channel.into(),
            rpm,
            duty,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_the_pump_floor() {
        let fan = FanChannel::fan("port1", "Port 1", 3).with_min_duty(10.0);
        assert_eq!(fan.clamp(0.0), 10.0);
        assert_eq!(fan.clamp(55.5), 55.5);
        assert_eq!(fan.clamp(140.0), 100.0);
        assert_eq!(fan.clamp(f32::NAN), 100.0, "unknown means full speed");
        let pump = FanChannel::pump("pump", "Pump", 50.0);
        assert_eq!(pump.kind, FanKind::Pump);
        assert_eq!(pump.lowest_duty(), 50.0);
        assert_eq!(pump.clamp(20.0), 50.0);
        // A floor above the hardware minimum wins.
        let odd = FanChannel::pump("p", "P", 60.0).with_min_duty(20.0);
        assert_eq!(odd.clamp(30.0), 60.0);
    }

    #[test]
    fn channels_serialise_for_the_api() {
        let v = serde_json::to_value(FanChannel::pump("pump", "Pump", 50.0)).unwrap();
        assert_eq!(v["kind"], "pump");
        assert_eq!(v["floor"], 50.0);
        assert_eq!(v["can_stop"], false);
        // How it is rescued: left out while not known, and not known when missing
        // (a channel from older JSON).
        assert!(v.get("rescued_by").is_none());
        let back: FanChannel = serde_json::from_value(v).unwrap();
        assert_eq!(back, FanChannel::pump("pump", "Pump", 50.0));
        let one = serde_json::to_value(FanChannel::fan("port1", "Port 1", 1).rescued_by_one_set()).unwrap();
        assert_eq!(one["rescued_by"], "one_set");
        let back: FanChannel = serde_json::from_value(one).unwrap();
        assert_eq!(back.rescued_by, RescueBy::OneSet);
        let itself = FanChannel::pump("pump", "Pump", 50.0).rescued_by_itself();
        assert_eq!(serde_json::to_value(&itself).unwrap()["rescued_by"], "itself");
        // A channel always left at full speed says so; the others leave the mark out.
        let full = FanChannel::pump("pump", "Pump", 50.0).always_left_at_full();
        assert_eq!(serde_json::to_value(&full).unwrap()["left_at_full"], true);
        assert_eq!(serde_json::from_value::<FanChannel>(serde_json::to_value(&full).unwrap()).unwrap(), full);
        assert!(serde_json::to_value(FanChannel::pump("pump", "Pump", 50.0)).unwrap().get("left_at_full").is_none());
        let steady = FanChannel::fan("fans", "Fans", 3).kept_steady();
        assert_eq!(serde_json::to_value(&steady).unwrap()["steady"], true);
        assert!(serde_json::to_value(FanChannel::fan("fans", "Fans", 3)).unwrap().get("steady").is_none());
        let r = serde_json::to_value(FanReading::new("port1", Some(1180), None)).unwrap();
        assert_eq!(
            r,
            serde_json::json!({"channel": "port1", "rpm": 1180, "duty": null})
        );
    }
}
