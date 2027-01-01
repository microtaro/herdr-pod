# 連絡と返信

受け手に任せて返信を求めない場合は `{"op":"peer","target":"Bot ID","purpose":"handoff","body":"引き継ぐ依頼"}` を使う。相手の回答が必要なら question、担当の進捗や成果の回収が必要なら `POD skills get orchestration` の手順を使う。

会話の操作例と同じ方法で `{"op":"peer","target":"Bot ID","purpose":"question","body":"質問"}` を送る。宛先を名寄せできないときは一覧で ID を確認する。回答待ちで発言が不要なら NO_REPLY だけでターンを終える。

未読の下見は `{"op":"check","peek":true}`。処理時に `{"op":"check"}` で受け取り、`{"op":"reply","message":123,"body":"回答"}` を元の依頼に返す。履歴は `{"op":"mail","root":123}`。自動配達済みの回答を重ねて送らない。グループの @名前 は相手を起動するため、必要な宛先だけに使う。
