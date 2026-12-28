-- Sidebar folders do not determine the working directory.
ALTER TABLE rooms ADD COLUMN home TEXT;
