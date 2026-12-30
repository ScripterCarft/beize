-- What apps from their vendors may of sound (ADR 0039 §3).
--
-- Each speaks to a pipewire-pulse of its own (beize-appsd, sound.rs), which
-- reaches PipeWire at a socket that is only for apps, or at the one for those
-- that may record. PipeWire itself notes which: whoever is there is an app
-- and may no more than that, whatever it says.
--
-- An app can make nothing but streams, no link either; WirePlumber links them,
-- so here is where it is decided:
--   * An app sees the outputs, the inputs if it may record, and what is its
--     own. Not: other programs, the sound cards.
--   * It plays to an output. It records from an input, if it may. What others
--     play it never hears: an output can be recorded, too (its monitor).
--   * It is never an output or an input itself: with a high priority it would
--     be the one that others play to.

cutils = require ("common-utils")
lutils = require ("linking-utils")
log = Log.open_topic ("s-beize")

SOCKET = "pipewire-apps"
SOCKET_MICROPHONE = "pipewire-apps-microphone"

function isApp (client)
  local socket = client:get_property ("pipewire.sec.socket")
  return socket == SOCKET or socket == SOCKET_MICROPHONE
end

function mayRecord (client)
  return client:get_property ("pipewire.sec.socket") == SOCKET_MICROPHONE
end

-- The app a node is of, and whether that is known: as WirePlumber starts, it
-- may hear of a node before it hears of its client. PipeWire itself writes
-- whose node it is.
function appOf (node)
  local id = tonumber (node:get_property ("client.id"))
  if id == nil then
    return nil, true
  end
  local client = cutils.get_object_manager ("client"):lookup {
    Constraint { "bound-id", "=", id, type = "gobject" },
  }
  return client and isApp (client) and client or nil, client ~= nil
end

function isOutput (media_class)
  return media_class == "Audio/Sink"
end

function isInput (media_class)
  return media_class == "Audio/Source" or media_class == "Audio/Source/Virtual"
end

-- What it sees. Nothing is the default, so what a new version of PipeWire
-- brings is not seen either.
apps_pm = PermissionManager ()
apps_pm:set_default_permissions (Perm.NONE)
apps_pm:set_core_permissions (Perm.RX)
-- What makes its streams. The others make things in PipeWire itself, outside
-- of any sandbox and nobody's: outputs, links, files.
apps_pm:add_interest_match_simple (Perm.RX, Interest {
  type = "factory",
  Constraint { "factory.name", "=", "client-node" },
})
-- Which output is the one to play to.
apps_pm:add_interest_match_simple (Perm.RX, Interest {
  type = "metadata",
  Constraint { "metadata.name", "=", "default" },
})
-- The numbers of what is connected, without a name.
apps_pm:add_interest_match_simple (Perm.R, Interest { type = "link" })
apps_pm:add_interest_match (function (_, client, other)
  return other ["bound-id"] == client ["bound-id"] and Perm.ALL or Perm.NONE
end, Interest { type = "client" })
apps_pm:add_interest_match (function (_, client, node)
  local owner = tonumber (node:get_property ("client.id"))
  if owner == client ["bound-id"] then
    return Perm.ALL
  end
  local media_class = node:get_property ("media.class")
  local app, known = appOf (node)
  if known and app == nil and (isOutput (media_class)
      or isInput (media_class) and mayRecord (client)) then
    return Perm.RX
  end
  return Perm.NONE
end, Interest { type = "node" })

SimpleEventHook {
  name = "client/find-beize-app-access",
  after = "client/find-config-access",
  before = { "client/find-flatpak-access", "client/find-snap-access",
             "client/find-portal-access", "client/find-default-access" },
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-access" },
    },
  },
  execute = function (event)
    local client = event:get_subject ()
    if isApp (client) then
      -- Itself first, while PipeWire still lets it wait (until it may read the
      -- core). The manager may not have heard of it yet, and an app that does
      -- not find itself is told "Protocol error" by its sound server.
      client:update_permissions { [client ["bound-id"]] = Perm.ALL }
      event:set_data ("permission-manager", apps_pm)
    end
  end
}:register ()

-- An app has streams and nothing else. At once, before others see much of it…
SimpleEventHook {
  name = "node/beize-app-has-streams",
  before = "node/create-item",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
    },
  },
  execute = function (event)
    local node = event:get_subject ()
    local media_class = node:get_property ("media.class")
    if appOf (node) and media_class ~= "Stream/Output/Audio"
        and media_class ~= "Stream/Input/Audio" then
      log:notice (node, "an app would be a device for others, and is not")
      event:stop_processing ()
      node:request_destroy ()
    end
  end
}:register ()

-- … and once more when it is known for good what it is taken for: an app can
-- change what it says of itself in between.
SimpleEventHook {
  name = "node/beize-app-is-no-device",
  before = { "default-nodes/rescan-trigger", "linking/rescan-trigger",
             "linking/rescan-trigger-on-linkable-added-removed",
             "linking/linkable-added-immediate", "linking/session-item-added" },
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "session-item-added" },
      Constraint { "event.session-item.interface", "=", "linkable" },
    },
  },
  execute = function (event)
    local si = event:get_subject ()
    local node = si:get_associated_proxy ("node")
    if si:get_property ("item.node.type") == "stream" or appOf (node) == nil then
      return
    end
    log:notice (node, "an app would be a device for others, and is not")
    event:stop_processing ()
    node:request_destroy ()
    si:remove ()
  end
}:register ()

-- Whether a stream was not linked because it was not known whose it is.
waits = false

SimpleEventHook {
  name = "linking/beize-app-known",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "client-added" },
    },
  },
  execute = function (event)
    if waits then
      waits = false
      event:get_source ():call ("schedule-rescan", "linking")
    end
  end
}:register ()

-- Whatever a stream asked for and the hooks before this one found for it.
SimpleEventHook {
  name = "linking/beize-app-target",
  after = { "linking/find-audio-group-target", "linking/find-best-target",
            "linking/find-default-target", "linking/find-defined-target",
            "linking/find-filter-target", "linking/find-media-role-target",
            "linking/find-media-role-sink-target",
            "linking/get-filter-from-target" },
  before = "linking/prepare-link",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-target" },
    },
  },
  execute = function (event)
    local _, _, si, si_props, _, target =
        lutils:unwrap_select_target_event (event)
    if target == nil then
      return
    end
    local app, known = appOf (si:get_associated_proxy ("node"))
    local target_app, target_known =
        appOf (target:get_associated_proxy ("node"))
    waits = waits or not (known and target_known)
    local allowed = known and target_known and target_app == nil
    if allowed and app ~= nil then
      local media_class = target:get_property ("media.class")
      if si_props ["item.node.direction"] == "output" then
        allowed = isOutput (media_class)
      else
        allowed = isInput (media_class) and mayRecord (app)
      end
    end
    if not allowed then
      log:info (si, "not for an app: " .. tostring (target))
      event:set_data ("target", nil)
    end
  end
}:register ()

-- Now, as WirePlumber's own: the first app is not to wait for it.
apps_pm:activate (Features.ALL, function (_, e)
  if e then
    log:warning ("what apps may see is not known: " .. tostring (e))
  end
end)
