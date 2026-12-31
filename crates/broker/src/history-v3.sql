-- Durable routing only. Process grants exist only in memory.
CREATE TABLE IF NOT EXISTS client_participants (
    name TEXT PRIMARY KEY NOT NULL CHECK (name NOT IN ('broker', 'user'))
);
CREATE TRIGGER IF NOT EXISTS client_name_reserved BEFORE INSERT ON agents
WHEN EXISTS (SELECT 1 FROM client_participants WHERE name = NEW.name)
BEGIN SELECT RAISE(ABORT, 'name belongs to a history participant'); END;
CREATE TRIGGER IF NOT EXISTS client_no_delivery BEFORE INSERT ON deliveries
WHEN EXISTS (SELECT 1 FROM client_participants WHERE name = NEW.recipient)
BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER IF NOT EXISTS client_name_free BEFORE INSERT ON client_participants
WHEN EXISTS (SELECT 1 FROM agents WHERE name = NEW.name)
BEGIN SELECT RAISE(ABORT, 'name belongs to an agent'); END;
CREATE TABLE IF NOT EXISTS client_projects (
    name TEXT NOT NULL REFERENCES client_participants(name),
    project TEXT NOT NULL,
    PRIMARY KEY(name, project)
) WITHOUT ROWID;
