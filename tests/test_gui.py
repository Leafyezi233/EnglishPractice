import pytest
from concurrent.futures import Future
from PySide6.QtWidgets import QApplication

from EnglishPractice import gui
from EnglishPractice.history import get_mastery, get_recent_attempts

@pytest.fixture(scope="module")
def app():
    instance = QApplication.instance() or QApplication([])
    yield instance

@pytest.fixture
def window(tmp_path, monkeypatch, app):
    db = tmp_path / "practice.db"
    monkeypatch.setenv("ENGLISHPRACTICE_HOME", str(tmp_path))
    monkeypatch.setenv("ENGLISHPRACTICE_CONFIG", str(tmp_path / "config.json"))
    monkeypatch.setenv("ENGLISHPRACTICE_DATABASE", str(db))
    monkeypatch.setenv("ENGLISHPRACTICE_SYSTEM_PROMPT", str(tmp_path / "system.txt"))
    monkeypatch.setenv("ENGLISHPRACTICE_USER_PROMPT", str(tmp_path / "user.txt"))
    monkeypatch.setattr(gui, "choose_symbol", lambda: "?")
    result = gui.PracticeWindow()
    yield result
    result.close()

def test_window_shows_symbol_and_saves_mastery(window):
    assert window.symbol_label.text() == "?"
    window.mastery.setValue(7)
    assert get_mastery("?", window.database_path) == 7

def test_empty_answer_is_reported_without_request(window, monkeypatch):
    monkeypatch.setattr(gui, "judge_answer", lambda *args: pytest.fail("must not call AI"))
    window.answer.clear()
    window._submit()
    assert "符号名称" in window.feedback.text()

def test_submit_records_async_ai_result(window, monkeypatch):
    future = Future()
    future.set_result({"correct": True, "feedback": "matched"})
    monkeypatch.setattr(window.executor, "submit", lambda *args: future)
    window.answer.setText("question mark")
    window._submit()
    window._finish_judgement(("?", "question mark", "question mark", future))
    assert "正确" in window.feedback.text()
    assert get_recent_attempts("?", database_path=window.database_path)[0][0] == 1

def test_unavailable_scheduler_disables_question_controls(window, monkeypatch):
    monkeypatch.setattr(gui, "choose_symbol", lambda: (_ for _ in ()).throw(RuntimeError("排除窗口已满")))
    window._next_question()
    assert "排除窗口已满" in window.feedback.text()
    assert not window.submit_button.isEnabled()
    assert not window.skip_button.isEnabled()
    assert not window.answer.isEnabled()
