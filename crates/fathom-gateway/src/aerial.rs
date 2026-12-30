// SPDX-License-Identifier: GPL-2.0-or-later

//! Orders for the antenna from a paired device: turn the rotator, stop it, or
//! choose a socket of the radio.
//!
//! They do not go over the station API. Any program of this computer can send
//! there, and there an antenna turns only after a press on the station panel.
//! These orders were pressed by someone the operator let do that, so the
//! station takes them from the gateway directly. There is no order for the
//! dial or the transmitter here.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use fathom_pairing::http::lock;

/// An order the station did not take for this long is dropped.
const LIFE: Duration = Duration::from_secs(2);
/// Somebody looks at the antenna for this long after a page asked.
const LOOKED: Duration = Duration::from_secs(3);
const MOST: usize = 8;

/// What a device wants of the antenna.
#[derive(Clone, Debug, PartialEq)]
pub enum AerialOrder {
    /// Turn to this bearing, 0 to under 360 degrees from true north, once.
    Turn(f64),
    /// Stop a turn.
    Stop,
    /// Choose the socket with this name.
    Choose(String),
}

/// What the gateway and the station pass each other about the antenna.
#[derive(Debug, Default)]
pub struct Aerials {
    orders: Mutex<Vec<(Instant, AerialOrder, String)>>,
    looked: Mutex<Option<Instant>>,
    said: Mutex<String>,
}

impl Aerials {
    /// The orders that wait, each with the name of the device.
    pub fn take(&self) -> Vec<(AerialOrder, String)> {
        std::mem::take(&mut *lock(&self.orders))
            .into_iter()
            .filter(|(at, ..)| at.elapsed() <= LIFE)
            .map(|(_, order, by)| (order, by))
            .collect()
    }

    /// Whether a device that may use the antenna has its page open.
    pub fn is_watched(&self) -> bool {
        lock(&self.looked).is_some_and(|at| at.elapsed() <= LOOKED)
    }

    /// Why the last order was not carried out.
    pub fn say(&self, why: &str) {
        *lock(&self.said) = why.into();
    }

    pub(crate) fn said(&self) -> String {
        lock(&self.said).clone()
    }

    pub(crate) fn look(&self) {
        *lock(&self.looked) = Some(Instant::now());
    }

    pub(crate) fn order(&self, order: AerialOrder, by: &str) -> Result<(), String> {
        let mut orders = lock(&self.orders);
        if orders.len() >= MOST {
            return Err("The station is busy".into());
        }
        self.say("");
        orders.push((Instant::now(), order, by.into()));
        Ok(())
    }
}
