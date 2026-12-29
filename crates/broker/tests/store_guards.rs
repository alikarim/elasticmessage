use rusqlite::Connection;

#[test]
fn claim_parent_and_closed_history_survive_reopening() {
    let db = Connection::open_in_memory().unwrap();
    db.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
    db.execute_batch(include_str!("../../../schemas/broker.sql"))
        .unwrap();
    db.execute_batch("
        INSERT INTO agents VALUES('a','project');
        INSERT INTO sessions(id,agent,host,pid,pid_start,state) VALUES('s','a','test',1,1,'idle');
        INSERT INTO messages(seq,id,thread,sender,kind,body,content,received_at) VALUES(1,'m','t','a','task','{}','',0);
        INSERT INTO obligations(message_seq,debtor,state,asked_at) VALUES(1,'a','answered',0);
    ").unwrap();
    for _ in 0..2 {
        assert!(
            db.execute("DELETE FROM obligations WHERE message_seq=1", [])
                .is_err()
        );
        assert!(
            db.execute("INSERT INTO claims VALUES(1,'a',1,'s',0,0)", [])
                .is_err()
        );
        assert!(
            db.execute(
                "INSERT INTO deliveries(message_seq,recipient,attempts) VALUES(1,'a',-1)",
                []
            )
            .is_err()
        );
        db.execute_batch(include_str!("../../../schemas/guards-v3.sql"))
            .unwrap();
    }
    db.execute(
        "INSERT INTO deliveries(message_seq,recipient) VALUES(1,'a')",
        [],
    )
    .unwrap();
    db.execute("INSERT INTO claims VALUES(1,'a',1,'s',0,0)", [])
        .unwrap();
    assert!(db.execute("DELETE FROM deliveries", []).is_err());
}
