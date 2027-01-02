-- Outside the backup domain. Each restore keeps the identity of the old
-- selection and the new one, including after the room becomes active.
CREATE TABLE issued(room TEXT, token TEXT, PRIMARY KEY(room,token)) STRICT;
CREATE TABLE floors(
    room TEXT PRIMARY KEY REFERENCES rooms, lease INTEGER, epoch INTEGER, clock INTEGER,
    refs INTEGER DEFAULT 0, keys INTEGER DEFAULT 0, names INTEGER DEFAULT 0
) STRICT;
CREATE TABLE reservations(
    room TEXT REFERENCES floors, name TEXT, owner TEXT, mode TEXT, retired INTEGER,
    PRIMARY KEY(room,name)
) STRICT;
CREATE TABLE charges(
    room TEXT REFERENCES floors, op TEXT, account BLOB, inc TEXT,
    PRIMARY KEY(room,op)
) STRICT;
CREATE INDEX by_account ON charges(room,account);
CREATE TABLE proofs(room TEXT REFERENCES rooms, digest TEXT, inc TEXT, PRIMARY KEY(room,digest)) STRICT;
CREATE TABLE work(
    room TEXT REFERENCES floors, message TEXT, inc TEXT, sender TEXT, debtor TEXT,
    attempt INTEGER, PRIMARY KEY(room,message)
) STRICT;
CREATE TRIGGER count_work AFTER INSERT ON work BEGIN
    UPDATE floors SET refs=refs+1 WHERE room=NEW.room;
END;
CREATE TRIGGER count_names AFTER INSERT ON reservations BEGIN
    UPDATE floors SET names=names+1 WHERE room=NEW.room;
END;
CREATE TRIGGER count_keys AFTER INSERT ON charges BEGIN
    UPDATE floors SET keys=keys+1 WHERE room=NEW.room;
END;

CREATE TABLE copying(cut TEXT PRIMARY KEY,room TEXT UNIQUE REFERENCES rooms) STRICT;
CREATE TABLE images(
    cut TEXT PRIMARY KEY, room TEXT REFERENCES floors, manifest TEXT NOT NULL,
    digest TEXT NOT NULL, UNIQUE(room,cut)
) STRICT;
CREATE TABLE restores(
    room TEXT, op TEXT, cut TEXT, generation INTEGER NOT NULL,
    old_slot TEXT NOT NULL, slot TEXT UNIQUE NOT NULL, inc TEXT UNIQUE NOT NULL,
    phase TEXT CHECK(phase IN ('held','staged','quarantined','sealed','published')),
    lease INTEGER, epoch INTEGER, high INTEGER, counts TEXT, seal TEXT, items INTEGER, reviewed INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY(room,op), UNIQUE(room,generation),
    FOREIGN KEY(room,op) REFERENCES actions(room,operation),
    FOREIGN KEY(room,cut) REFERENCES images(room,cut)
) STRICT;
CREATE TABLE inventory(
    room TEXT, generation INTEGER, message TEXT, sender TEXT, recipient TEXT,
    reason TEXT, attempt INTEGER,
    PRIMARY KEY(room,generation,message,recipient,reason),
    FOREIGN KEY(room,generation) REFERENCES restores(room,generation)
) STRICT;
PRAGMA user_version=2;
