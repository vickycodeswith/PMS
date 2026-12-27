-- Custom component labels: each component can carry a colour (#rrggbb) chosen per project.
ALTER TABLE components ADD COLUMN IF NOT EXISTS color text;
