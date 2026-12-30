-- Lets the latest ratings and meals of an account be read without the ones before them.
CREATE INDEX rating_by_time ON rating (account, at);

DROP INDEX meal_by_day;
CREATE INDEX meal_by_time ON meal (account, day, at);
