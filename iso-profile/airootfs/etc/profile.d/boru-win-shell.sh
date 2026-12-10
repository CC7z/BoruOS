# Börü OS Global Shell Integration (`börü win` / `boru win` + boru_ui PYTHONPATH)

if [ -d /usr/lib/boru-os ]; then
  case ":${PYTHONPATH:-}:" in
    *":/usr/lib/boru-os:"*) ;;
    *) export PYTHONPATH="/usr/lib/boru-os${PYTHONPATH:+:${PYTHONPATH}}" ;;
  esac
fi

boru() {
  /usr/local/bin/boru "$@"
}

börü() {
  /usr/local/bin/boru "$@"
}
