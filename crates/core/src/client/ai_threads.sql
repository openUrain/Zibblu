CREATE TABLE IF NOT EXISTS ai_thread_turns (
   seq INTEGER PRIMARY KEY AUTOINCREMENT,
   prompt_id TEXT UNIQUE NOT NULL REFERENCES ai_local_prompts(id) ON DELETE CASCADE,
   thread TEXT NOT NULL, title TEXT, revision TEXT, replay_answer INTEGER NOT NULL DEFAULT 0, summary TEXT, epoch INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS ai_thread_order ON ai_thread_turns(thread,seq);
CREATE TRIGGER IF NOT EXISTS ai_forget_prompt AFTER UPDATE OF prompt_text,reply_deleted ON ai_local_prompts
BEGIN
   UPDATE ai_thread_turns SET epoch=epoch+1,summary=NULL,
       revision=CASE WHEN seq >= (SELECT seq FROM ai_thread_turns WHERE prompt_id=OLD.id) THEN NULL ELSE revision END
     WHERE thread=(SELECT thread FROM ai_thread_turns WHERE prompt_id=OLD.id);
END;
CREATE TRIGGER IF NOT EXISTS ai_forget_item AFTER DELETE ON ai_prompt_items
BEGIN
   UPDATE ai_thread_turns SET epoch=epoch+1,summary=NULL,
       revision=CASE WHEN seq >= (SELECT seq FROM ai_thread_turns WHERE prompt_id=OLD.prompt_id) THEN NULL ELSE revision END
     WHERE thread=(SELECT thread FROM ai_thread_turns WHERE prompt_id=OLD.prompt_id);
END;
CREATE TRIGGER IF NOT EXISTS ai_forget_reply AFTER DELETE ON ai_local_replies
BEGIN
   UPDATE ai_thread_turns SET epoch=epoch+1,summary=NULL,
       revision=CASE WHEN seq >= (SELECT seq FROM ai_thread_turns WHERE prompt_id=OLD.prompt_id) THEN NULL ELSE revision END
     WHERE thread=(SELECT thread FROM ai_thread_turns WHERE prompt_id=OLD.prompt_id);
END;
