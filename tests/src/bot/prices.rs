//! The arithmetic of the NPC shop (Plan/19 §7.3, §7.4; WP-TEST-19): what a purchase and a sale must cost, from the base price of the
//! item and the shop rates, computed with `flyff_rules::item::price` (the code the server handlers and the browser call). The scenarios
//! compare the penya the bot's mirror saw change with these numbers: "exact penya arithmetic against the rules".
//!
//! The server also has a purchase and a sales tax of the continent (the tax seam `TaxHooks`, `NoTax` until WP-ECON-08): with none, as
//! here, nothing is withheld. A server with taxes would need `purchase_rate` / `sales_rate` in [`ShopRates`].

use flyff_rules::item::price::{buy_unit_price, sell_unit_price};

/// The rates a shop price depends on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShopRates {
    /// `rates.shop_cost` (`None` = 1.0).
    pub shop_cost: Option<f32>,
    /// The event factor of a purchase (`EventFunc.lua`; 1.0 when it has no buy function).
    pub buy_event: f32,
    /// The event factor of a sale.
    pub sell_event: f32,
    /// The purchase tax rate of the continent (`None` = not taxable).
    pub purchase_tax: Option<f32>,
    /// The sales tax rate of the continent (`None` = not taxable).
    pub sales_tax: Option<f32>,
}

impl Default for ShopRates {
    fn default() -> Self {
        ShopRates {
            shop_cost: None,
            buy_event: 1.0,
            sell_event: 1.0,
            purchase_tax: None,
            sales_tax: None,
        }
    }
}

/// What a purchase delivers and costs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Purchase {
    /// Pieces delivered (0: the purchase is refused with `TID_GAME_LACKMONEY`).
    pub num: i64,
    /// The penya paid, tax included.
    pub total: i64,
    /// The price of one piece before tax.
    pub unit: i64,
}

impl ShopRates {
    /// The price of one piece before tax (`buy_unit_price`; `cost` is the item's `dwCost`, `u32::MAX` = `NULL_ID` = -1).
    pub fn buy_unit(&self, cost: u32) -> i64 {
        let c = cost as i32; // BOUNDS: NULL_ID reads as -1 like `GetCost`
        i64::from(buy_unit_price(c, self.shop_cost, self.buy_event, false, self.purchase_tax).unit)
    }

    /// `BuyItem{num}` against a stock entry of `stack` pieces with `gold` penya: the count is `min(num, stack, gold / unit)`
    /// (the unit before tax), the total adds the tax of each piece.
    pub fn buy(&self, cost: u32, num: i32, stack: i32, gold: i64) -> Purchase {
        let c = cost as i32; // BOUNDS: NULL_ID reads as -1
        let p = buy_unit_price(c, self.shop_cost, self.buy_event, false, self.purchase_tax);
        let unit = i64::from(p.unit);
        let n = i64::from(num).min(i64::from(stack)).min(gold / unit);
        if n <= 0 {
            return Purchase {
                num: 0,
                total: 0,
                unit,
            };
        }
        Purchase {
            num: n,
            total: (unit + i64::from(p.tax)) * n,
            unit,
        }
    }

    /// `SellItem{num}` of `have` pieces of an item with base price `cost`: `num` is clamped to the stack, the total is
    /// `max(unit * num, 1)` (a quarter of the price per piece, at least 1, less the sales tax).
    pub fn sell(&self, cost: u32, num: i32, have: i32) -> i64 {
        let c = cost as i32; // BOUNDS: NULL_ID reads as -1
        let n = num.min(have).max(1);
        let s = sell_unit_price(c, self.sell_event, self.sales_tax);
        (i64::from(s.unit) * i64::from(n)).max(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_purchase_is_clamped_by_the_stack_and_by_what_the_gold_pays() {
        let r = ShopRates::default();
        // 20 penya a piece
        assert_eq!(r.buy_unit(20), 20);
        assert_eq!(
            r.buy(20, 3, 99, 1000),
            Purchase {
                num: 3,
                total: 60,
                unit: 20
            }
        );
        // 45 penya pay two pieces
        assert_eq!(
            r.buy(20, 10, 99, 45),
            Purchase {
                num: 2,
                total: 40,
                unit: 20
            }
        );
        // the stack limits it
        assert_eq!(r.buy(20, 10, 4, 1000).num, 4);
        // nothing affordable
        assert_eq!(r.buy(20, 1, 99, 19).num, 0);
    }

    #[test]
    fn a_sale_pays_a_quarter_of_the_price_and_at_least_one_penya() {
        let r = ShopRates::default();
        assert_eq!(r.sell(20, 1, 3), 5);
        assert_eq!(r.sell(20, 3, 3), 15);
        // more than the stack is the stack
        assert_eq!(r.sell(20, 9, 3), 15);
        // a price below 4 still pays one
        assert_eq!(r.sell(3, 1, 1), 1);
        // an unpriced item (NULL_ID) pays one
        assert_eq!(r.sell(u32::MAX, 1, 1), 1);
    }

    #[test]
    fn taxes_are_withheld_per_piece() {
        let r = ShopRates {
            purchase_tax: Some(0.05),
            sales_tax: Some(0.05),
            ..ShopRates::default()
        };
        // 100 a piece + 5 tax; the count is limited by the unit before tax
        let p = r.buy(100, 2, 99, 1000);
        assert_eq!((p.num, p.total), (2, 210));
        // a quarter of 100 is 25, less 1 tax (25 * 0.05 = 1.25 -> 1) per piece
        assert_eq!(r.sell(100, 2, 5), 48);
    }
}
