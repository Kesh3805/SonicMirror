-- 0007_feature_conditions.sql
--
-- What a measurement takes for granted, such as an assumed playback level.

ALTER TABLE audio_features ADD COLUMN conditions TEXT;
