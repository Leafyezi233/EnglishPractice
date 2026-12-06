"""PySide6 desktop interface for punctuation-name practice."""
import os
import sys
from concurrent.futures import ThreadPoolExecutor

from PySide6.QtCore import QObject, Qt, Signal
from PySide6.QtGui import QFont
from PySide6.QtWidgets import (
    QApplication, QHBoxLayout, QLabel, QLineEdit, QMainWindow,
    QPushButton, QSpinBox, QVBoxLayout, QWidget,
)

from EnglishPractice.ai_judge import judge_answer
from EnglishPractice.config import initialize_files
from EnglishPractice.history import get_mastery, record_attempt, set_mastery
from EnglishPractice.scheduler import choose_symbol
from EnglishPractice.symbols import SYMBOLS

class _Signals(QObject):
    judged = Signal(object)

class PracticeWindow(QMainWindow):
    def __init__(self):
        super().__init__()
        initialize_files(
            database_path=os.environ.get("ENGLISHPRACTICE_DATABASE") or None
        )
        self.database_path = os.environ.get("ENGLISHPRACTICE_DATABASE") or None
        self.executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="answer-check")
        self._closed = False
        self.signals = _Signals(self)
        self.signals.judged.connect(self._finish_judgement)
        self.current_symbol = None
        self.setWindowTitle("EnglishPractice — 符号名称练习")
        self.setMinimumSize(540, 410)
        self._build_ui()
        self._next_question()

    def _build_ui(self):
        root = QWidget(self)
        layout = QVBoxLayout(root)
        layout.setContentsMargins(32, 26, 32, 26)
        layout.setSpacing(16)

        title = QLabel("符号名称专项练习")
        title.setStyleSheet("font-size: 24px; font-weight: 700;")
        subtitle = QLabel("看符号，输入它的英文名称")
        subtitle.setStyleSheet("color: #687386; font-size: 14px;")
        self.symbol_label = QLabel()
        self.symbol_label.setAlignment(Qt.AlignmentFlag.AlignCenter)
        self.symbol_label.setMinimumHeight(118)
        self.symbol_label.setStyleSheet("font-size: 64px; font-weight: 600; background: #f1f5f9; border-radius: 16px; color: #17324d;")

        self.answer = QLineEdit()
        self.answer.setPlaceholderText("例如：comma")
        self.answer.setMinimumHeight(46)
        self.answer.setStyleSheet("font-size: 17px; padding: 8px 12px;")
        self.answer.returnPressed.connect(self._submit)

        actions = QHBoxLayout()
        self.submit_button = QPushButton("检查答案")
        self.submit_button.setDefault(True)
        self.submit_button.clicked.connect(self._submit)
        self.skip_button = QPushButton("跳过")
        self.skip_button.clicked.connect(self._next_question)
        actions.addWidget(self.submit_button)
        actions.addWidget(self.skip_button)

        self.feedback = QLabel(" ")
        self.feedback.setWordWrap(True)
        self.feedback.setMinimumHeight(38)
        self.feedback.setStyleSheet("font-size: 14px;")

        mastery_row = QHBoxLayout()
        mastery_row.addWidget(QLabel("自评掌握度"))
        self.mastery = QSpinBox()
        self.mastery.setRange(0, 10)
        self.mastery.setToolTip("数值越高，之后越少抽到这个符号")
        self.mastery.valueChanged.connect(self._save_mastery)
        mastery_row.addWidget(self.mastery)
        mastery_row.addWidget(QLabel("0 = 需要多练，10 = 已掌握"))
        mastery_row.addStretch(1)

        layout.addWidget(title)
        layout.addWidget(subtitle)
        layout.addWidget(self.symbol_label)
        layout.addWidget(self.answer)
        layout.addLayout(actions)
        layout.addWidget(self.feedback)
        layout.addLayout(mastery_row)
        layout.addStretch(1)
        root.setLayout(layout)
        self.setCentralWidget(root)

    def _next_question(self):
        try:
            self.current_symbol = choose_symbol()
        except RuntimeError as error:
            self.current_symbol = None
            self.symbol_label.setText("—")
            self.feedback.setText(f"{error}\n请检查最近出题限制或重启练习。")
            self.submit_button.setEnabled(False)
            self.skip_button.setEnabled(False)
            self.answer.setEnabled(False)
            return
        self.symbol_label.setText(self.current_symbol)
        self.answer.clear()
        self.feedback.setText(" ")
        previous_signal_state = self.mastery.blockSignals(True)
        try:
            self.mastery.setValue(round(get_mastery(self.current_symbol, self.database_path)))
        finally:
            self.mastery.blockSignals(previous_signal_state)
        self.submit_button.setEnabled(True)
        self.answer.setFocus()

    def _submit(self):
        answer = self.answer.text().strip()
        if not answer or self.current_symbol is None:
            self.feedback.setText("请先输入符号名称。")
            return
        symbol = self.current_symbol
        canonical = dict(SYMBOLS)[symbol]
        self.submit_button.setEnabled(False)
        self.skip_button.setEnabled(False)
        self.answer.setEnabled(False)
        self.feedback.setText("正在請 AI 判定…")
        future = self.executor.submit(judge_answer, symbol, answer, canonical)
        future.add_done_callback(lambda result: self.signals.judged.emit((symbol, answer, canonical, result)))

    def _finish_judgement(self, payload):
        if self._closed:
            return
        symbol, answer, canonical, future = payload
        try:
            result = future.result()
            correct = result["correct"]
            record_attempt(symbol, answer, correct, self.database_path)
            feedback = str(result.get("feedback", ""))
            self.feedback.setText(("✓ 正确" if correct else "✗ 不匹配") + f" — {feedback}（标准答案：{canonical}）")
            self.feedback.setStyleSheet("font-size: 14px; color: #16803c;" if correct else "font-size: 14px; color: #b42318;")
        except Exception as error:
            self.feedback.setStyleSheet("font-size: 14px; color: #b42318;")
            self.feedback.setText(f"判定失败，未记录本题：{error}")
        self.answer.setEnabled(True)
        self.submit_button.setEnabled(True)
        self.skip_button.setEnabled(True)
        self.answer.setFocus()

    def _save_mastery(self, value):
        if self.current_symbol is not None:
            set_mastery(self.current_symbol, value, self.database_path)

    def closeEvent(self, event):
        self._closed = True
        self.executor.shutdown(wait=False, cancel_futures=True)
        super().closeEvent(event)

def run_gui():
    app = QApplication.instance() or QApplication(sys.argv)
    app.setFont(QFont("Segoe UI", 10))
    window = PracticeWindow()
    window.show()
    return app.exec()
