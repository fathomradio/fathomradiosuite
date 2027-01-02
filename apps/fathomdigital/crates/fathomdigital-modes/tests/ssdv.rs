//! Pictures in packets, whole and with holes.

use fathomdigital_modes::ssdv::{made_up, packets, Album, Picture};

fn picture(sent: &[Vec<u8>]) -> Picture {
    let mut album = Album::default();
    for packet in packets(&sent.concat()) {
        album.add(packet, 0);
    }
    let picture = album.pictures().last().unwrap().clone();
    picture
}

#[test]
fn a_whole_picture_is_put_together_in_any_order() {
    let sent = made_up("N0CALL", 3, 20, 12);
    assert!(sent.len() > 5 && sent.iter().all(|packet| packet.len() == 256));
    let whole = picture(&sent);
    assert_eq!((whole.call(), whole.number()), ("N0CALL", 3));
    assert_eq!(whole.size(), (320, 192));
    assert_eq!((whole.heard(), whole.missing()), (sent.len(), 0));
    assert!(whole.ended());
    let jpeg = whole.jpeg();
    assert!(jpeg.starts_with(&[0xFF, 0xD8, 0xFF]) && jpeg.ends_with(&[0xFF, 0xD9]));
    let back: Vec<_> = sent.iter().rev().cloned().collect();
    assert_eq!(picture(&back).jpeg(), jpeg);
}

#[test]
fn a_hole_costs_only_its_own_part() {
    let sent = made_up("N0CALL", 0, 20, 12);
    for gone in 0..sent.len() {
        let mut rest = sent.clone();
        rest.remove(gone);
        let holed = picture(&rest);
        let at_end = gone + 1 == sent.len();
        assert_eq!(holed.missing(), usize::from(!at_end));
        assert_eq!(holed.ended(), !at_end);
        assert_eq!(holed.size(), (320, 192));
        assert!(holed.jpeg().len() < picture(&sent).jpeg().len());
    }
}

#[test]
fn wrong_bytes_are_repaired_and_noise_is_no_packet() {
    let mut sent = made_up("N0CALL", 0, 8, 8);
    let whole = picture(&sent).jpeg();
    for packet in &mut sent {
        for n in 0..16 {
            packet[2 + n * 15] ^= 0x5A;
        }
    }
    let stream = [&[0x55, 0x55, 0x66][..], &sent.concat()].concat();
    let read = packets(&stream);
    assert_eq!(read.len(), sent.len());
    assert!(read.iter().all(|packet| packet.repaired == 16));
    assert_eq!(picture(&sent).jpeg(), whole);
    // One more is too many.
    sent[0][250] ^= 1;
    assert_eq!(packets(&sent[0]).len(), 0);
    let mut x = 1u32;
    let noise: Vec<u8> = (0..200_000)
        .map(|_| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 24) as u8
        })
        .collect();
    assert_eq!(packets(&noise), []);
}

#[test]
fn the_correction_may_be_left_out() {
    let sent = made_up("N0CALL", 0, 8, 8);
    let bare: Vec<Vec<u8>> = sent.iter().map(|packet| packet[1..224].to_vec()).collect();
    assert_eq!(packets(&bare.concat()).len(), sent.len());
    assert_eq!(picture(&bare).jpeg(), picture(&sent).jpeg());
}

#[test]
fn the_same_number_again_is_another_picture() {
    let mut album = Album::default();
    let add = |album: &mut Album, sent: &[Vec<u8>]| {
        let read = packets(&sent.concat()).into_iter();
        read.map(|packet| album.add(packet, 0).map(|(key, _)| key))
            .collect::<Vec<_>>()
    };
    let first = made_up("N0CALL", 0, 8, 8);
    assert!(add(&mut album, &first).iter().all(|key| *key == Some(1)));
    assert!(add(&mut album, &first).iter().all(Option::is_none));
    let other = made_up("N0CALL", 0, 8, 9);
    assert!(add(&mut album, &other).iter().all(|key| *key == Some(2)));
    assert_eq!(album.pictures().count(), 2);
}
