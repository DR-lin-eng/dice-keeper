use dice_domain::{roll, DiceLimits};
use proptest::prelude::*;
use rand_chacha::{rand_core::SeedableRng, ChaCha20Rng};

proptest! {
    #[test]
    fn bounded_dice_never_escape_their_range(count in 1u32..20, faces in 1u32..1000) {
        let expression=format!("{count}d{faces}");let mut rng=ChaCha20Rng::seed_from_u64(7);
        let outcome=roll(&expression,&mut rng,DiceLimits::default()).unwrap();
        prop_assert!(outcome.value>=count as i64);
        prop_assert!(outcome.value<=(count*faces) as i64);
        prop_assert!(outcome.terms[0].results.iter().all(|v|*v>=1&&*v<=faces));
    }
}
