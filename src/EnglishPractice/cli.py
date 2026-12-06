"""Interactive practice loop."""
import os
from EnglishPractice.config import initialize_files, load_config
from EnglishPractice.history import get_mastery, record_attempt, set_mastery
from EnglishPractice.ai_judge import judge_answer
from EnglishPractice.scheduler import choose_symbol
from EnglishPractice.symbols import SYMBOLS

def run():
    initialize_files()
    database_path = os.environ.get("ENGLISHPRACTICE_DATABASE") or None
    print("符号名称专项练习；输入 q 退出。")
    while True:
        try:
            symbol = choose_symbol()
        except RuntimeError as error:
            print(str(error))
            break
        canonical_name = dict(SYMBOLS)[symbol]
        print("\n符号： " + symbol)
        answer = input("英文名称：").strip()
        if answer.lower() in ("q", "quit", "exit"):
            break
        try:
            result = judge_answer(symbol, answer, canonical_name)
            correct = result["correct"]
            record_attempt(symbol, answer, correct, database_path)
            outcome = "✓ 正确" if correct else "✗ 不匹配"
            print(outcome + " — " + str(result.get("feedback", "")) + f"（标准答案：{canonical_name}）")
        except Exception as error:
            print("AI 判定失败，未记录本题：" + str(error))
            continue
        old_value = get_mastery(symbol, database_path)
        raw = input(f"掌握度 0-10（越高越少出现，回车保持 {old_value:g}）：").strip()
        if raw:
            try:
                low, high = load_config(os.environ.get("ENGLISHPRACTICE_CONFIG") or None).get("mastery_range", [0, 10])
                set_mastery(symbol, max(low, min(high, float(raw))), database_path)
            except ValueError:
                print("输入无效，保持原掌握度。")
