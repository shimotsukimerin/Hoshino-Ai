const Discord = require('discord.js');
const config = require('../config.json');

module.exports = async (client) => {

  await client.user.setPresence({
    activities: [
      {
        name: `you.`,
        type: Discord.ActivityType.Listening
      }
    ],
    status: 'online'
  });

  console.log(`Logged in as ${client.user.tag}`);

};