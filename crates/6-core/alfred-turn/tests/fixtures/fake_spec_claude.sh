#!/bin/sh
# Поддельный claude для спекуляции. Последний аргумент — файл журнала: туда пишется каждая строка stdin.
# Реплика с «долго» зависает до `interrupt`; с «альфа» даёт план «открой блокнот».
for SPEC_LOG; do :; done
printf '%s\n' '{"type":"system","subtype":"init","session_id":"sess-1","model":"fake-model","tools":[]}'
result='{"type":"result","subtype":"success","is_error":false,"duration_ms":5,"num_turns":1,"result":"ok","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0}}'
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$SPEC_LOG"
  case "$line" in
    *'"type":"user"'*)
      case "$line" in
        *долго*)
          printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"open notepad\n"}}}'
          IFS= read -r next
          printf '%s\n' "$next" >> "$SPEC_LOG"
          printf '%s\n' '{"type":"result","subtype":"error_during_execution","is_error":true,"duration_ms":5,"num_turns":1,"result":"interrupted","usage":{"input_tokens":1,"output_tokens":1,"cache_read_input_tokens":0}}'
          ;;
        *альфа*)
          printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"open notepad\nsay Блокнот\ndone\n"}}}'
          printf '%s\n' "$result"
          ;;
        *)
          printf '%s\n' '{"type":"stream_event","event":{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"say Ответ\ndone\n"}}}'
          printf '%s\n' "$result"
          ;;
      esac
      ;;
  esac
done
