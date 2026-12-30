-- Proposed compatibility guards only. No process grants are stored here.
CREATE TABLE IF NOT EXISTS app_endpoints (
    name TEXT PRIMARY KEY NOT NULL CHECK (name NOT IN ('broker', 'user'))
);
CREATE TRIGGER IF NOT EXISTS app_name_reserved BEFORE INSERT ON agents
WHEN EXISTS (SELECT 1 FROM app_endpoints WHERE name = NEW.name)
BEGIN SELECT RAISE(ABORT, 'name belongs to an application endpoint'); END;
CREATE TRIGGER IF NOT EXISTS app_no_delivery BEFORE INSERT ON deliveries
WHEN EXISTS (SELECT 1 FROM app_endpoints WHERE name = NEW.recipient)
BEGIN SELECT RAISE(IGNORE); END;
CREATE TRIGGER IF NOT EXISTS app_name_free BEFORE INSERT ON app_endpoints
WHEN EXISTS (SELECT 1 FROM agents WHERE name = NEW.name)
BEGIN SELECT RAISE(ABORT, 'name belongs to an agent'); END;
