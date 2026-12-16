//! Guessing hidden information from a player's view.
//!
//! Version 0 knows only what is conserved: every resource card is in the bank,
//! in my hand, or in an opponent's hand, and each opponent's card count is
//! public. Hidden cards are dealt at random from what is unaccounted for.
//! The belief tracker (Milestone 4) will replace the uniform deal with one
//! weighted by what each opponent was seen to collect, trade and lose.

use hexwright_engine::resources::BANK_PER_RESOURCE;
use hexwright_engine::{DevCard, HiddenGuess, PlayerView, Resource, ResourceSet, Rng};

pub fn sample_hidden(view: &PlayerView, rng: &mut Rng) -> HiddenGuess {
    sample_hidden_with(view, rng, None)
}

/// Like `sample_hidden`, but uses `known_hands` (for example from the belief
/// tracker) for opponents' resource cards when given.
pub fn sample_hidden_with(
    view: &PlayerView,
    rng: &mut Rng,
    known_hands: Option<Vec<ResourceSet>>,
) -> HiddenGuess {
    let n = view.players.len();

    // Resource cards held by opponents, by kind.
    let mut pool: Vec<Resource> = Vec::new();
    for r in Resource::ALL {
        let held = BANK_PER_RESOURCE as i32 - view.bank.get(r) as i32 - view.hand.get(r) as i32;
        pool.extend(std::iter::repeat_n(r, held.max(0) as usize));
    }
    rng.shuffle(&mut pool);
    let mut hands = vec![ResourceSet::EMPTY; n];
    let mut it = pool.into_iter();
    for (p, hand) in hands.iter_mut().enumerate() {
        if p == view.me as usize {
            continue;
        }
        for _ in 0..view.players[p].card_count {
            if let Some(r) = it.next() {
                hand.add(&ResourceSet::single(r, 1));
            }
        }
    }

    let hands = match known_hands {
        Some(h) => h,
        None => hands,
    };

    // Development cards not yet seen: the full deck minus my cards and every played card.
    let mut unseen: Vec<DevCard> = Vec::new();
    for (card, count) in DevCard::DECK {
        let i = card.index();
        let played: u32 = view
            .players
            .iter()
            .map(|o| o.played_dev_cards[i] as u32)
            .sum();
        let mine = view.dev_cards[i] as u32 + view.new_dev_cards[i] as u32;
        let left = (count as u32).saturating_sub(played + mine);
        unseen.extend(std::iter::repeat_n(card, left as usize));
    }
    rng.shuffle(&mut unseen);
    let mut dev_cards = vec![[0u8; 5]; n];
    let mut new_dev_cards = vec![[0u8; 5]; n];
    for p in 0..n {
        if p == view.me as usize {
            continue;
        }
        let info = &view.players[p];
        for k in 0..info.dev_card_count {
            if let Some(c) = unseen.pop() {
                if k < info.new_dev_card_count {
                    new_dev_cards[p][c.index()] += 1;
                } else {
                    dev_cards[p][c.index()] += 1;
                }
            }
        }
    }
    unseen.truncate(view.dev_deck_size);
    HiddenGuess {
        hands,
        dev_cards,
        new_dev_cards,
        deck: unseen,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hexwright_engine::{Config, GameState};

    #[test]
    fn sampled_states_conserve_cards_and_match_public_counts() {
        let mut g = GameState::new(Config::default(), 5);
        let mut rng = Rng::new(1);
        let mut bot = crate::WeightedRandomBot::new(2);
        use crate::Bot;
        for _ in 0..3000 {
            if g.is_over() {
                break;
            }
            let me = g.actor();
            let view = g.view(me);
            let guess = sample_hidden(&view, &mut rng);
            let s = view.to_state(&guess, 9);
            for p in 0..g.num_players() as usize {
                assert_eq!(s.players[p].hand.total(), g.players[p].hand.total());
                assert_eq!(s.players[p].dev_card_count(), g.players[p].dev_card_count());
            }
            assert_eq!(s.dev_deck.len(), g.dev_deck.len());
            for r in 0..5 {
                let held: u32 = s.players.iter().map(|p| p.hand.0[r] as u32).sum();
                assert_eq!(held + s.bank.0[r] as u32, 19);
            }
            let legal = g.legal_actions();
            let a = bot.act(&view, &legal);
            g.apply(a).unwrap();
        }
    }
}
