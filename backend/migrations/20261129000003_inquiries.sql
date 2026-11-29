-- "Start a Conversation" enquiries from the website.
CREATE TABLE inquiries (
    id          UUID PRIMARY KEY,
    name        TEXT NOT NULL CHECK (char_length(name) BETWEEN 2 AND 120),
    email       TEXT NOT NULL CHECK (char_length(email) BETWEEN 3 AND 254),
    company     TEXT NOT NULL DEFAULT '' CHECK (char_length(company) <= 160),
    role        TEXT NOT NULL DEFAULT '' CHECK (char_length(role) <= 120),
    topic       TEXT NOT NULL CHECK (topic IN ('platform', 'consulting', 'solutions', 'broadcast', 'other')),
    message     TEXT NOT NULL CHECK (char_length(message) BETWEEN 10 AND 4000),
    status      TEXT NOT NULL DEFAULT 'new' CHECK (status IN ('new', 'answered', 'archived')),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE INDEX inquiries_created_idx ON inquiries (created_at DESC);
