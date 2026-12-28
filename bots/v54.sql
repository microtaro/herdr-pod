CREATE TRIGGER remove_run_history AFTER DELETE ON runs BEGIN
 DELETE FROM removed_work WHERE run=OLD.id;
END;
CREATE TRIGGER remove_legacy_message_receipt AFTER DELETE ON messages BEGIN
 DELETE FROM legacy_receipts WHERE message=OLD.id;
END;
