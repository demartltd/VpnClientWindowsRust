//! Slint callbacks for checkout / compare sheets.

use std::cell::RefCell;
use std::rc::Rc;

use demar_vpn_core::pay::CheckoutIntent;
use slint::ComponentHandle;

use crate::snackbar::Snackbar;
use crate::AppWindow;

use super::{
    do_pay, open_checkout, open_compare, purchase_intent_for_account, refresh_checkout_ui,
    set_str, show_checkout_promo_alert, CURRENCY, PERIOD, TIER,
};

pub fn wire(ui: &AppWindow, _snacks: Rc<RefCell<Snackbar>>) {
    {
        let ui_weak = ui.as_weak();
        ui.on_account_purchase(move || {
            if let Some(ui) = ui_weak.upgrade() {
                open_checkout(&ui, purchase_intent_for_account());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_checkout_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_currency(move |eur| {
            if let Some(ui) = ui_weak.upgrade() {
                set_str(&CURRENCY, if eur { "EUR" } else { "RUB" });
                refresh_checkout_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_tier(move |vip| {
            if let Some(ui) = ui_weak.upgrade() {
                set_str(&TIER, if vip { "vip" } else { "plus" });
                refresh_checkout_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_period(move |id| {
            if let Some(ui) = ui_weak.upgrade() {
                set_str(&PERIOD, id.as_str());
                refresh_checkout_ui(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_promo(move || {
            if let Some(ui) = ui_weak.upgrade() {
                show_checkout_promo_alert(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_compare(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_checkout_open(false);
                open_compare(&ui);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_checkout_pay(move || {
            if let Some(ui) = ui_weak.upgrade() {
                do_pay(&ui, ui_weak.clone());
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_compare_dismissed(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_compare_open(false);
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        ui.on_compare_buy(move || {
            if let Some(ui) = ui_weak.upgrade() {
                ui.set_compare_open(false);
                open_checkout(&ui, CheckoutIntent::Buy);
            }
        });
    }
}
