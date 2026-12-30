-- What apps from their vendors may of sound and cameras (ADR 0039 §3, §4).
--
-- For sound each speaks to a pipewire-pulse of its own (beize-appsd, sound.rs), which
-- reaches PipeWire at a socket that is only for apps, or at the one for those
-- that may ask to record. PipeWire itself notes which: whoever is there is an app
-- and may no more than that, whatever it says. For the camera it gets a connection
-- from xdg-desktop-portal, which says whose it is; PipeWire knows the portal by its
-- process, and lets nobody change afterwards what that said.
--
-- An app can make nothing but streams, no link either; WirePlumber links them,
-- so here is where it is decided:
--   * An app sees the outputs, the inputs if it may ask for them, and what is its
--     own. Not: other programs, the sound cards.
--   * It plays to an output. It records from an input, once the person said
--     so. What others play it never hears: an output can be recorded, too (its
--     monitor).
--   * By the connection for cameras it sees those and nothing else, and films once
--     the person said so.
--   * It is never an output or an input itself: with a high priority it would
--     be the one that others play to.

cutils = require ("common-utils")
lutils = require ("linking-utils")
log = Log.open_topic ("s-beize")

SOCKET = "pipewire-apps"
SOCKET_MICROPHONE = "pipewire-apps-microphone"
-- What a stream hears that waits for the person's answer: its number, once it
-- has one.
silence_id = nil

-- The app whose connection for cameras this is, by its own word: only the
-- portal's counts.
function saysItFilms (client)
  local app_id = client:get_property ("pipewire.access.portal.app_id")
  return app_id and string.match (app_id, "^io%.beize%.app%.(.+)$")
end

function filmingApp (client)
  return client:get_property ("pipewire.access") == "portal"
      and saysItFilms (client) or nil
end

function isApp (client)
  local socket = client:get_property ("pipewire.sec.socket")
  return socket == SOCKET or socket == SOCKET_MICROPHONE
      or filmingApp (client) ~= nil
end

function mayAsk (client)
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

function isCamera (node)
  return node:get_property ("media.class") == "Video/Source"
      and node:get_property ("media.role") == "Camera"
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
-- Which output is the one to play to. For cameras nobody needs it, nor when
-- others play.
apps_pm:add_interest_match (function (_, client, _)
  return filmingApp (client) and Perm.NONE or Perm.RX
end, Interest {
  type = "metadata",
  Constraint { "metadata.name", "=", "default" },
})
-- The numbers of what is connected, without a name.
apps_pm:add_interest_match (function (_, client, _)
  return filmingApp (client) and Perm.NONE or Perm.R
end, Interest { type = "link" })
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
  if filmingApp (client) then
    return known and app == nil and isCamera (node) and Perm.RX or Perm.NONE
  end
  if known and app == nil and (isOutput (media_class)
      or isInput (media_class) and mayAsk (client)) then
    return Perm.RX
  end
  -- PipeWire links a stream only to what its app sees.
  if silence_id ~= nil and node ["bound-id"] == silence_id and mayAsk (client) then
    return Perm.R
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
    if not isApp (client) and saysItFilms (client) then
      -- The portal's, before PipeWire knew that it is the portal: it would see
      -- and may everything. The portal does not hand it over, and it ends here.
      log:notice (client, "a connection for cameras that is not known as the portal's")
      event:stop_processing ()
      client:request_destroy ()
      return
    end
    if isApp (client) then
      -- Itself first, while PipeWire still lets it wait (until it may read the
      -- core). The manager may not have heard of it yet, and an app that does
      -- not find itself is told "Protocol error" by its sound server.
      client:update_permissions { [client ["bound-id"]] = Perm.ALL }
      event:set_data ("permission-manager", apps_pm)
    end
  end
}:register ()

-- Whoever has a connection for cameras is told once it may see them: until then
-- the portal keeps it, for an app looks only once. WirePlumber itself would say
-- it a moment before, and it can be said only once.
SimpleEventHook {
  name = "client/beize-app-may-not-look-yet",
  after = { "client/find-portal-access", "client/find-default-access" },
  before = "client/apply-access",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-access" },
    },
  },
  execute = function (event)
    if filmingApp (event:get_subject ()) then
      event:set_data ("effective-access", nil)
    end
  end
}:register ()

SimpleEventHook {
  name = "client/beize-app-may-look",
  after = "client/apply-access",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-access" },
    },
  },
  execute = function (event)
    local client = event:get_subject ()
    if filmingApp (client) then
      client:update_properties { ["pipewire.access.effective"] = "beize-camera" }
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
    local app = appOf (node)
    if app == nil then
      return
    end
    local stream
    if filmingApp (app) then
      stream = media_class == "Stream/Input/Video"
    else
      stream = media_class == "Stream/Output/Audio"
          or media_class == "Stream/Input/Audio"
    end
    if not stream then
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

-- The person is asked (ADR 0039 §4). In here only the shell looks; no app sees
-- it. A stream that wants to record stands in it with `microphone.wish`, its
-- serial and the process of its app's sound server, one that wants to film with
-- `camera.wish`, its serial and its app; the shell answers with `microphone.answer`
-- or `camera.answer`, the serial and `allow` or `deny`. The serial, for
-- PipeWire gives a stream's number to another once it is gone. It is
-- WirePlumber's own: PipeWire's `object.serial` an app can write over, and
-- then nobody could take back what the stream may.
--
-- Until then a stream for the camera is linked to nothing: an app waits for the
-- first image anyway. One for the microphone hears silence: one that is linked to nothing is given
-- up by its server after half a minute, and an app may hang on it. Whatever
-- goes wrong, it stays at that.
wishes = ImplMetadata ("beize-apps")
wishes_ready = false
-- By the stream's number: its serial, for which right it is, who wants it, and
-- whether it may; and that number by the serial, which is what is left of it when
-- it goes.
asked = {}
numbers = {}

silence = LocalNode ("adapter", {
  ["factory.name"] = "support.null-audio-sink",
  ["node.name"] = "beize-silence",
  ["node.description"] = "Silence",
  -- An output nobody plays to, which is recorded: PipeWire has no silent input.
  -- Nobody lists what is of this class.
  ["media.class"] = "Audio/Sink/Internal",
  -- Nor is it ever the best there is for a stream of another program: only sound
  -- goes to sound.
  ["media.type"] = "Silence",
  ["audio.position"] = "FL,FR",
  ["node.virtual"] = true,
  ["priority.session"] = 0,
  ["priority.driver"] = 0,
})
silence:activate (Feature.Proxy.BOUND, function (_, e)
  if e then
    log:warning ("apps that wait for an answer have no silence: " .. tostring (e))
    return
  end
  silence_id = silence ["bound-id"]
  -- An app may have been let in before.
  apps_pm:update_permissions ()
end)

function isSilence (si)
  return silence_id ~= nil and tonumber (si:get_property ("node.id")) == silence_id
end

-- Whether the person let this stream of the app record or film; asks, if not yet.
function mayHave (node, client)
  local id = node ["bound-id"]
  local serial = node.id
  if asked [id] == nil or asked [id].serial ~= serial then
    local app = filmingApp (client)
    asked [id] = {
      serial = serial,
      right = app and "camera" or "microphone",
      who = app or tostring (client:get_property ("pipewire.sec.pid")),
      may = false,
    }
    numbers [serial] = id
    if wishes_ready then
      wish (id)
    end
  end
  return asked [id].may
end

function wish (id)
  local stream = asked [id]
  wishes:set (id, stream.right .. ".wish", "Spa:String",
      stream.serial .. " " .. stream.who)
end

SimpleEventHook {
  name = "linking/beize-app-answered",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "metadata-changed" },
      Constraint { "metadata.name", "=", "beize-apps" },
      Constraint { "event.subject.key", "c", "microphone.answer", "camera.answer" },
      Constraint { "event.subject.value", "is-present" },
    },
  },
  execute = function (event)
    local props = event:get_properties ()
    local id = tonumber (props ["event.subject.id"])
    local serial, answer = string.match (props ["event.subject.value"], "^(%d+) (%a+)$")
    local stream = asked [id]
    if stream == nil or stream.serial ~= tonumber (serial)
        or props ["event.subject.key"] ~= stream.right .. ".answer" then
      return
    end
    local si = cutils.get_object_manager ("session-item"):lookup {
      type = "SiLinkable",
      Constraint { "node.id", "=", id },
    }
    if si == nil then
      return
    end
    if answer ~= "allow" then
      log:info (si, "the person does not let it record")
      stream.may = false
      si:get_associated_proxy ("node"):request_destroy ()
    elseif not stream.may then
      log:info (si, "the person lets it record")
      stream.may = true
      -- Off the silence, and as if it had never been there: a stream that says
      -- it is not to be moved would stay.
      local flags = lutils:get_flags (si.id)
      local link = flags.peer_id and lutils.lookupLink (si.id, flags.peer_id)
      if link then
        link:remove ()
      end
      lutils:clear_flags (si.id)
      event:get_source ():call ("schedule-rescan", "linking")
    end
  end
}:register ()

SimpleEventHook {
  name = "node/beize-app-asks-no-more",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-removed" },
    },
  },
  execute = function (event)
    local node = event:get_subject ()
    local id = numbers [node.id]
    if id ~= nil then
      numbers [node.id] = nil
    end
    if id ~= nil and asked [id].serial == node.id then
      local right = asked [id].right
      asked [id] = nil
      wishes:set (id, right .. ".wish", nil, nil)
      wishes:set (id, right .. ".answer", nil, nil)
    end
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
    local _, _, si, si_props, si_flags, target =
        lutils:unwrap_select_target_event (event)
    if target == nil then
      return
    end
    -- Only the streams of apps that wait get it, below.
    if isSilence (target) then
      event:set_data ("target", nil)
      return
    end
    local node = si:get_associated_proxy ("node")
    local app, known = appOf (node)
    local target_app, target_known =
        appOf (target:get_associated_proxy ("node"))
    waits = waits or not (known and target_known)
    local allowed = known and target_known and target_app == nil
    if allowed and app ~= nil and filmingApp (app) then
      allowed = si_props ["item.node.direction"] == "input"
          and isCamera (target:get_associated_proxy ("node"))
      if allowed and not mayHave (node, app) then
        -- Not "no target": that it would be told, and end.
        event:stop_processing ()
        return
      end
    elseif allowed and app ~= nil then
      local media_class = target:get_property ("media.class")
      if si_props ["item.node.direction"] == "output" then
        allowed = isOutput (media_class)
      else
        allowed = isInput (media_class) and mayAsk (app)
        if allowed and not mayHave (node, app) then
          local quiet = cutils.get_object_manager ("session-item"):lookup {
            type = "SiLinkable",
            Constraint { "node.id", "=", silence_id or -1 },
          }
          if quiet == nil then
            -- It comes, and then all are looked at again. Without a target the
            -- stream would be told that there is none, and end.
            event:stop_processing ()
            return
          end
          si_flags.can_passthrough = false
          event:set_data ("target", quiet)
          return
        end
      end
    end
    if not allowed then
      log:info (si, "not for an app: " .. tostring (target))
      event:set_data ("target", nil)
    end
  end
}:register ()

wishes:activate (Features.ALL, function (_, e)
  if e then
    log:warning ("the person cannot be asked: " .. tostring (e))
    return
  end
  wishes_ready = true
  for id in pairs (asked) do
    wish (id)
  end
end)

-- Now, as WirePlumber's own: the first app is not to wait for it.
apps_pm:activate (Features.ALL, function (_, e)
  if e then
    log:warning ("what apps may see is not known: " .. tostring (e))
  end
end)

-- A camera is called what its maker calls it, without the serial number that
-- PipeWire takes from udev into its name: a browser tells pages apart by that.
SimpleEventHook {
  name = "monitor/beize-camera-name",
  after = "monitor/v4l2/name-node",
  before = "monitor/v4l2/create-node",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "create-v4l2-device-node" },
    },
  },
  execute = function (event)
    local properties = event:get_data ("node-properties")
    local device = event:get_subject ().properties
    local number = string.match (properties ["api.v4l2.path"] or "", "(%d+)$")
    local model = (device ["device.vendor.id"] or "") .. "."
        .. (device ["device.product.id"] or "")
    properties ["node.name"] = "camera." .. model:gsub ("[^%w%.]", "")
        .. "." .. (number or "0")
    properties ["node.description"] = device ["device.product.name"]
        or device ["api.v4l2.cap.card"] or "Camera"
    event:set_data ("node-properties", properties)
  end
}:register ()
