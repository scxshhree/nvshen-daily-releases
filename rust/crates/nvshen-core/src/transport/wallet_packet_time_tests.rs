use super::*;

fn response(command: u16, value: Value) -> Vec<u8> {
    let codec = Codec::new(crate::PROTOCOL).unwrap();
    let body = codec::encode_fields(&codec.schema.recv[&command.to_string()], &value, 0).unwrap();
    codec::frame(command, &body).unwrap()
}

#[tokio::test]
async fn actor_wallet_one_packet_timestamp_is_shared_by_coin_and_diamond_trackers() {
    let (session, mut actor, mut peer, _, _) = close_diagnostic_tests::seeded_actor().await;
    let mut observed = Vec::new();
    for (command, value) in [
        (10302, json!({"lev":80,"coin":50000,"gold":100,"red_gold":7})),
        (
            10305,
            json!({"assets":[
                {"label":1,"val":49999},{"label":3,"val":99},{"label":4,"val":6}
            ]}),
        ),
    ] {
        peer.write_all(&response(command, value)).await.unwrap();
        tokio::time::timeout(Duration::from_secs(4), actor.stream.readable())
            .await
            .unwrap()
            .unwrap();
        actor.drain_scope_input().unwrap();
        let coin = actor.coins.snapshot();
        let wallet = actor.wallet.snapshot();
        let coin = coin.values().unwrap();
        let wallet = wallet.values().unwrap();
        observed.push((
            command,
            coin.coin().observation(),
            wallet.gold().observation(),
            wallet.red_gold().observation(),
            coin.full_baseline(),
            wallet.full_baseline(),
        ));
    }
    let shutdown = actor.stream.shutdown().await;
    let mut byte = [0];
    let eof = tokio::time::timeout(Duration::from_secs(4), peer.read(&mut byte)).await;
    drop(actor);
    let closed = tokio::time::timeout(Duration::from_secs(4), session.close()).await;
    assert!(shutdown.is_ok() && matches!(eof, Ok(Ok(0))) && closed.is_ok());
    assert_eq!(observed.len(), 2);
    for (command, coin, gold, red, coin_base, wallet_base) in observed {
        eprintln!(
            "[wallet-packet-pair] command={command} coin_seq={} gold_seq={} red_seq={} \
             coin_gold_same={} coin_red_same={} full_same={}",
            coin.sequence(),
            gold.sequence(),
            red.sequence(),
            coin == gold,
            coin == red,
            coin_base == wallet_base,
        );
        assert_eq!(coin, gold, "one native {command} packet has one observation time");
        assert_eq!(coin, red, "one native {command} packet has one observation time");
        assert_eq!(coin_base, wallet_base, "same native full-baseline frame");
    }
}
