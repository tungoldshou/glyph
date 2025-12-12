ALTER TABLE entries ADD COLUMN category TEXT;
UPDATE entries SET category = 'login' WHERE category IS NULL;
