#!/bin/sh
# Поддельный claude для плана: на каждую реплику хозяина печатает план тремя дельтами
# (граница между кусками посреди строки) и итог хода.
printf '%s\n' '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake-model","tools":[]}'
while IFS= read -r line; do
  case "$line" in
    *'"type":"user"'*)
      for part in 'open note' 'pad\nsay Гото' 'во\ndone\n'; do
        printf '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"%s"}}}\n' "$part"
      done
      printf '%s\n' '{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"open notepad\nsay Готово\ndone\n"}]}}'
      printf '%s\n' '{"type":"result","subtype":"success","is_error":false,"duration_ms":5,"num_turns":1,"result":"ok","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":7,"cache_creation_input_tokens":3}}'
      ;;
  esac
done
